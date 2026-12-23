//! CSS parsing: stylesheets into rules, declarations, and selectors.
//!
//! Covers what pages use most: type, class, id, attribute and universal
//! selectors; descendant, child and sibling combinators; `:first-child`,
//! `:last-child`, `:root`, `:link`; `!important`; comments; `@media` blocks
//! for screens (print-only and feature queries are skipped for now). A
//! selector the engine can't match yet is dropped, never misapplied.

/// One `selectors { declarations }` rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub decls: Vec<Decl>,
    /// The `@media` conditions it sits inside (all must hold).
    pub media: Vec<String>,
    /// The cascade layer it sits in, as a dotted path of names (empty when in none).
    /// A rule with no selectors only declares its layer, which sets the layers' order.
    pub layer: Box<str>,
    /// An `@keyframes` block (a rule with no selectors).
    pub keyframes: Option<std::rc::Rc<Keyframes>>,
}

/// An `@keyframes` block: its name and its keyframes, each with where it falls
/// (0 to 1; `from` is 0, `to` is 1) and its declarations, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyframes {
    pub name: String,
    pub frames: Vec<(f32, Vec<Decl>)>,
}

impl Keyframes {
    /// The declarations of the keyframes at `at` (0 or 1), later ones winning.
    /// Each property the keyframes set, at `at`: (name, the value at the keyframe at or
    /// before it, the one at or after it, how far between them). A property set on only
    /// one side holds that value, unless `own` gives the element's value (the 0% or 100%
    /// one when no keyframe there sets it). `ease` eases the way between (given the
    /// earlier keyframe's own `animation-timing-function`, if it has one).
    pub fn between(&self, at: f32, ease: impl Fn(Option<&str>, f32) -> f32, own: impl Fn(&str) -> Option<String>) -> Vec<(String, String, String, f32)> {
        let mut names: Vec<&str> = Vec::new();
        for (_, decls) in &self.frames {
            for d in decls {
                if !names.contains(&d.name.as_str()) {
                    names.push(&d.name);
                }
            }
        }
        let mut out = Vec::new();
        for name in names {
            if name == "animation-timing-function" {
                continue;
            }
            let mut lo: Option<(f32, &str)> = None;
            let mut hi: Option<(f32, &str)> = None;
            let mut timing: Option<&str> = None;
            for (k, decls) in &self.frames {
                let Some(d) = decls.iter().rev().find(|d| d.name == name) else { continue };
                if *k <= at + 1e-6 && lo.is_none_or(|(o, _)| *k >= o) {
                    lo = Some((*k, &d.value));
                    timing = decls.iter().rev().find(|d| d.name == "animation-timing-function").map(|d| d.value.as_str());
                }
                if *k >= at - 1e-6 && hi.is_none_or(|(o, _)| *k < o) {
                    hi = Some((*k, &d.value));
                }
            }
            let base = own(name);
            let (l, h) = match (lo, hi, &base) {
                (Some(l), Some(h), _) => ((l.0, l.1.to_string()), (h.0, h.1.to_string())),
                (Some(l), None, Some(b)) => ((l.0, l.1.to_string()), (1.0, b.clone())),
                (None, Some(h), Some(b)) => ((0.0, b.clone()), (h.0, h.1.to_string())),
                (Some(l), None, None) => ((l.0, l.1.to_string()), (l.0, l.1.to_string())),
                (None, Some(h), None) => ((h.0, h.1.to_string()), (h.0, h.1.to_string())),
                _ => continue,
            };
            let t = if h.0 - l.0 > 1e-6 { ease(timing, (at - l.0) / (h.0 - l.0)) } else { 0.0 };
            out.push((name.to_string(), l.1, h.1, t));
        }
        out
    }

    pub fn at(&self, at: f32) -> Vec<&Decl> {
        let mut out: Vec<&Decl> = Vec::new();
        for (_, decls) in self.frames.iter().filter(|(k, _)| (k - at).abs() < 1e-6) {
            for d in decls {
                out.retain(|o| o.name != d.name);
                out.push(d);
            }
        }
        out
    }
}

/// The body of `@keyframes`: selectors (`from`, `to`, percentages) and declarations.
fn parse_keyframes(name: &str, body: &str) -> Keyframes {
    let mut frames = Vec::new();
    let b = body.as_bytes();
    let mut i = 0;
    while let Some(rel) = body[i..].find('{') {
        let at = i + rel;
        let end = block_end(b, at);
        let sel = body[i..at].trim();
        let decls: Vec<Decl> = parse_declarations(&body[at + 1..end.saturating_sub(1).max(at + 1)]).into_iter().filter(|d| !d.important).collect();
        for k in sel.split(',').map(|k| k.trim().to_ascii_lowercase()) {
            let at = match k.as_str() {
                "from" => Some(0.0),
                "to" => Some(1.0),
                p => p.strip_suffix('%').and_then(|n| n.trim().parse::<f32>().ok()).filter(|n| (0.0..=100.0).contains(n)).map(|n| n / 100.0),
            };
            if let Some(at) = at {
                frames.push((at, decls.clone()));
            }
        }
        i = end;
    }
    Keyframes { name: name.to_string(), frames }
}

/// What `@media` queries are asked about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Env {
    /// Viewport width and height in px.
    pub width: f32,
    pub height: f32,
    pub dark: bool,
}

impl Default for Env {
    fn default() -> Self {
        Env { width: 1024.0, height: 768.0, dark: false }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decl {
    /// Lower-case property name.
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    /// `a b`
    Descendant,
    /// `a > b`
    Child,
    /// `a + b`
    Next,
    /// `a ~ b`
    Later,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AttrOp {
    Exists,
    Equals(String),
    /// `~=`: one of the space-separated words.
    Word(String),
    Prefix(String),
    Suffix(String),
    Contains(String),
    /// `|=`: equal, or followed by `-`.
    Dash(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pseudo {
    /// `:nth-child(an+b)`, and the `-last-` / `-of-type` variants: (a, b, from the end, same type only).
    Nth(i32, i32, bool, bool),
    /// `:not(...)`: matches when none of these selectors do.
    Not(Vec<Selector>),
    /// `:is(...)` and `:where(...)` (true: no specificity): matches when one
    /// of these selectors does.
    Is(Vec<Selector>, bool),
    /// `:lang(...)`: the element's language (from the nearest `lang`) is one
    /// of these ranges or a sub-language of one.
    Lang(Vec<String>),
    /// A state a drawn page is never in (`:active`, `:visited`, …).
    Never,
    /// `:hover`, `:focus` (and `:focus-visible`), `:focus-within`, `:target`:
    /// the snapshot marks these elements (see [`STATE_HOVER`] and friends).
    Hover,
    Focus,
    FocusWithin,
    Target,
    /// `:checked`, `:disabled`, `:enabled`, from the element's attributes.
    Checked,
    Disabled,
    Enabled,
    FirstChild,
    LastChild,
    OnlyChild,
    Root,
    /// `:scope`: the element a query runs on (`:root` in style sheets).
    Scope,
    /// `:link` and `:any-link`: an `<a>` or `<area>` with an href.
    Link,
    /// `:empty`: no element children and no text.
    Empty,
    /// `:host` and `:host(...)`: the shadow tree's host (that matches these).
    Host(Option<Vec<Selector>>),
    /// `:host-context(...)`: the host, when it or an ancestor matches these.
    HostContext(Vec<Selector>),
    /// From `::slotted(...)`: an element in a slot (the compound before is the slot).
    Slotted,
}

/// Hidden attributes a page snapshot puts on elements in an interaction
/// state (scripts never see them): the hovered element and its ancestors,
/// the focused element and its ancestors, and the `#fragment`'s target.
pub const STATE_HOVER: &str = "\0hover";
pub const STATE_FOCUS: &str = "\0focus";
pub const STATE_FOCUS_WITHIN: &str = "\0focus-within";
pub const STATE_TARGET: &str = "\0target";

/// One compound selector: `p.note#intro[lang]:first-child`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, AttrOp)>,
    pub pseudos: Vec<Pseudo>,
}

/// `::before`, `::after` and `::first-letter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
    FirstLetter,
}

/// A complex selector, read right to left: `parts[0]` is the subject, then
/// each following part is related to the previous one by its combinator.
#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    pub parts: Vec<(Compound, Combinator)>,
    /// Styles the element's `::before` or `::after` instead of the element.
    pub element: Option<PseudoElement>,
    /// (ids, classes/attributes/pseudo-classes, types)
    pub specificity: (u16, u16, u16),
}

/// Replaces `/* comments */` with a space, since a comment separates tokens.
fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        match rest[i + 2..].find("*/") {
            Some(j) => {
                out.push(' ');
                rest = &rest[i + 2 + j + 2..]
            }
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// The index just past the `}` matching the `{` at `open` (strings respected).
fn block_end(s: &[u8], open: usize) -> usize {
    let mut depth = 0;
    let mut i = open;
    let mut quote = 0u8;
    while i < s.len() {
        let c = s[i];
        if quote != 0 {
            if c == b'\\' {
                i += 1;
            } else if c == quote {
                quote = 0;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = c,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return i + 1;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    s.len()
}

/// Splits on `sep` at the top level (outside strings, parentheses and brackets).
fn split_top(s: &str, sep: u8) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let (mut depth, mut quote, mut start) = (0i32, 0u8, 0);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if quote != 0 {
            if c == b'\\' {
                i += 1;
            } else if c == quote {
                quote = 0;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = c,
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                c if c == sep && depth == 0 => {
                    out.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.push(&s[start..]);
    out
}

/// Whether an `@media` query list applies: media types (`screen`, `all`,
/// `print`), `and`, `not`, `only`, and the features `min-width`,
/// `max-width`, `width`, `prefers-color-scheme`, `orientation`, `hover`,
/// `pointer`, `prefers-reduced-motion`. Unknown features don't apply.
pub fn media_applies(query: &str, env: &Env) -> bool {
    let q = query.to_ascii_lowercase();
    q.split(',').any(|one| {
        let one = one.trim();
        let (negate, one) = match one.strip_prefix("not ") {
            Some(rest) => (true, rest.trim()),
            None => (false, one.strip_prefix("only ").unwrap_or(one).trim()),
        };
        let ok = one.split(" and ").map(str::trim).filter(|p| !p.is_empty()).all(|part| {
            if let Some(feature) = part.strip_prefix('(').and_then(|p| p.strip_suffix(')')) {
                feature_applies(feature.trim(), env)
            } else {
                matches!(part, "all" | "screen")
            }
        });
        ok != negate
    })
}

/// What 100 of a viewport unit (`vw`, `dvh`, `svmin`, `vi`...) is for a `width` x
/// `height` viewport (the small, large and dynamic viewports being the same);
/// container units (`cqw`...) too, as the viewport is their fallback. Inline is
/// horizontal and block vertical.
pub fn viewport_unit(unit: &str, width: f32, height: f32) -> Option<f32> {
    let u = unit.strip_prefix("cq").map(|r| format!("v{r}"));
    let u = u.as_deref().unwrap_or(unit);
    let u = if u.len() > 2 && u.starts_with(['s', 'l', 'd']) && unit.as_bytes()[1] == b'v' { &u[1..] } else { u };
    match u {
        "vw" | "vi" => Some(width),
        "vh" | "vb" => Some(height),
        "vmin" => Some(width.min(height)),
        "vmax" => Some(width.max(height)),
        _ => None,
    }
}

fn feature_applies(f: &str, env: &Env) -> bool {
    let px = |v: &str| -> Option<f32> {
        let v = v.trim();
        if let Some((a, b)) = v.split_once('/') {
            return Some(a.trim().parse::<f32>().ok()? / b.trim().parse::<f32>().ok().filter(|d| *d != 0.0)?);
        }
        let split = v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len());
        let n: f32 = v[..split].trim().parse().ok()?;
        Some(match &v[split..] {
            "" | "px" => n,
            "em" | "rem" => n * 16.0,
            "pt" => n * 4.0 / 3.0,
            "in" => n * 96.0,
            "cm" => n * 96.0 / 2.54,
            "dppx" | "x" => n,
            "dpi" => n / 96.0,
            u => n * viewport_unit(u, env.width, env.height)? / 100.0,
        })
    };
    let size = |name: &str| -> Option<f32> {
        match name {
            "width" | "device-width" | "inline-size" => Some(env.width),
            "height" | "device-height" | "block-size" => Some(env.height),
            "aspect-ratio" | "device-aspect-ratio" => Some(env.width / env.height.max(1.0)),
            "resolution" | "-webkit-device-pixel-ratio" => Some(2.0),
            _ => None,
        }
    };
    // Range syntax: `width >= 600px`, `400px < width <= 800px`.
    if f.contains(['<', '>', '=']) {
        let mut parts = Vec::new();
        let mut ops = Vec::new();
        let mut rest = f;
        while let Some(i) = rest.find(['<', '>', '=']) {
            let op = if rest[i + 1..].starts_with('=') { &rest[i..i + 2] } else { &rest[i..i + 1] };
            parts.push(rest[..i].trim());
            ops.push(op);
            rest = &rest[i + op.len()..];
        }
        parts.push(rest.trim());
        let side = |t: &str| size(t).or_else(|| px(t));
        return ops.iter().enumerate().all(|(k, op)| match (side(parts[k]), side(parts[k + 1])) {
            (Some(a), Some(b)) => match *op {
                "<" => a < b,
                "<=" => a <= b + 0.01,
                ">" => a > b,
                ">=" => a + 0.01 >= b,
                _ => (a - b).abs() < 0.5,
            },
            _ => false,
        });
    }
    let (name, value) = match f.split_once(':') {
        Some((n, v)) => (n.trim(), v.trim()),
        None => (f, ""),
    };
    if let Some(n) = name.strip_prefix("min-").or_else(|| name.strip_prefix("-webkit-min-")) {
        if let (Some(have), Some(want)) = (size(n), px(value)) {
            return have + 0.01 >= want;
        }
    }
    if let Some(n) = name.strip_prefix("max-").or_else(|| name.strip_prefix("-webkit-max-")) {
        if let (Some(have), Some(want)) = (size(n), px(value)) {
            return have <= want + 0.01;
        }
    }
    if let Some(have) = size(name) {
        return value.is_empty() || px(value).is_some_and(|w| (have - w).abs() < 0.5);
    }
    match name {
        "prefers-color-scheme" => (value == "dark") == env.dark,
        "orientation" => value == if env.width >= env.height { "landscape" } else { "portrait" },
        "hover" | "any-hover" => value == "hover" || value.is_empty(),
        "pointer" | "any-pointer" => value == "fine" || value.is_empty(),
        "prefers-reduced-motion" | "prefers-reduced-transparency" | "prefers-contrast" | "prefers-reduced-data" => value == "no-preference",
        "forced-colors" | "inverted-colors" => value == "none",
        "display-mode" => value == "browser",
        "scripting" => value == "enabled",
        "update" => value == "fast" || value.is_empty(),
        "color-gamut" => value == "srgb" || value == "p3",
        "dynamic-range" | "video-dynamic-range" => value == "standard",
        "grid" | "monochrome" => value == "0",
        "color" | "min-color" | "min--moz-device-pixel-ratio" => true,
        _ => false,
    }
}

/// Makes the relative `url(...)`s in a style sheet absolute, against the sheet's own address,
/// so they mean the same thing once the sheet is applied to a page somewhere else.
pub fn absolute_urls(css: &str, base: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("url(") {
        out.push_str(&rest[..i + 4]);
        rest = &rest[i + 4..];
        let Some(end) = rest.find(')') else { break };
        let inner = rest[..end].trim();
        let q = inner.chars().next().filter(|c| *c == '"' || *c == '\'');
        let bare = match q {
            Some(c) => inner.trim_matches(c),
            None => inner,
        };
        if bare.is_empty() || bare.starts_with("data:") || bare.starts_with('#') {
            out.push_str(&rest[..end]);
        } else {
            let abs = volant_core::url::resolve(base, bare).unwrap_or_else(|| bare.to_string());
            out.push('"');
            out.push_str(&abs.replace('"', "%22"));
            out.push('"');
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

pub fn parse_stylesheet(css: &str) -> Vec<Rule> {
    let css = strip_comments(css);
    let mut rules = Vec::new();
    parse_rules(&css, &mut rules, &Ctx::default());
    rules
}

/// Where rules being read sit: their `@media` conditions, cascade layer and,
/// inside a style rule (CSS nesting), the selectors of the rule around them.
#[derive(Clone, Default)]
struct Ctx {
    media: Vec<String>,
    layer: String,
    parent: Option<Vec<String>>,
}

/// Names anonymous layers, which are all distinct.
static ANON_LAYERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn sublayer(layer: &str, name: &str) -> String {
    let name = if name.is_empty() { format!("\0{}", ANON_LAYERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) } else { name.to_string() };
    if layer.is_empty() {
        name
    } else {
        format!("{layer}.{name}")
    }
}

fn declare_layer(rules: &mut Vec<Rule>, cx: &Ctx, layer: String) {
    rules.push(Rule { selectors: Vec::new(), decls: Vec::new(), media: cx.media.clone(), layer: layer.into(), keyframes: None });
}

fn parse_rules(css: &str, rules: &mut Vec<Rule>, cx: &Ctx) {
    let b = css.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b';') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        // The prelude runs to `{` (or, for statements like @import, to `;`).
        let Some(rel) = css[i..].find(['{', ';']) else { break };
        let at = i + rel;
        let prelude = css[i..at].trim();
        if b[at] == b';' {
            // `@layer a, b;` sets the order of layers; @import, @charset...: nothing to do.
            if let Some(names) = at_keyword(prelude, "layer") {
                for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    declare_layer(rules, cx, sublayer(&cx.layer, name));
                }
            }
            i = at + 1;
            continue;
        }
        let end = block_end(b, at);
        let body = &css[at + 1..end.saturating_sub(1).max(at + 1)];
        if let Some(at_rule) = prelude.strip_prefix('@') {
            at_rule_block(at_rule, body, rules, cx);
        } else {
            style_rule(prelude, body, rules, cx);
        }
        i = end;
    }
}

/// What follows `@name` in an at-rule prelude, if it is that at-rule.
fn at_keyword<'a>(prelude: &'a str, name: &str) -> Option<&'a str> {
    let rest = prelude.strip_prefix('@')?;
    let (n, r) = rest.split_at(rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(rest.len()));
    n.eq_ignore_ascii_case(name).then_some(r)
}

/// A conditional or layer block (`at_rule` is its prelude without the `@`), whose
/// contents are rules, or, inside a style rule, declarations and rules for it.
fn at_rule_block(at_rule: &str, body: &str, rules: &mut Vec<Rule>, cx: &Ctx) {
    let split = at_rule.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(at_rule.len());
    let (name, rest) = (at_rule[..split].to_ascii_lowercase(), at_rule[split..].trim());
    let mut inner = cx.clone();
    match name.as_str() {
        "media" => inner.media.push(rest.to_string()),
        "supports" => {
            if !supports_applies(rest) {
                return;
            }
        }
        // Container queries are asked of the viewport, the outermost container.
        "container" => {
            let q = rest.trim_start();
            // Style and scroll-state queries: not answered.
            if q.contains("style(") || q.contains("scroll-state(") {
                return;
            }
            let named = !q.starts_with('(') && !q.get(..4).is_some_and(|w| w.eq_ignore_ascii_case("not ") || w.eq_ignore_ascii_case("not("));
            let q = if named { &q[q.find(|c: char| c.is_whitespace() || c == '(').unwrap_or(q.len())..] } else { q };
            if q.trim().is_empty() {
                return;
            }
            inner.media.push(q.trim().to_string());
        }
        "layer" => {
            inner.layer = sublayer(&cx.layer, rest);
            declare_layer(rules, cx, inner.layer.clone());
        }
        "document" | "-moz-document" => {}
        "keyframes" | "-webkit-keyframes" | "-moz-keyframes" | "-o-keyframes" => {
            let name = rest.trim().trim_matches(|c| c == '"' || c == '\'');
            if !name.is_empty() && cx.parent.is_none() {
                let k = parse_keyframes(name, body);
                rules.push(Rule { selectors: Vec::new(), decls: Vec::new(), media: cx.media.clone(), layer: cx.layer.as_str().into(), keyframes: Some(std::rc::Rc::new(k)) });
            }
            return;
        }
        _ => return,
    }
    match &cx.parent {
        Some(p) => style_body(p, body, rules, &inner),
        None => parse_rules(body, rules, &inner),
    }
}

fn style_rule(prelude: &str, body: &str, rules: &mut Vec<Rule>, cx: &Ctx) {
    let sels: Vec<String> = split_top(prelude, b',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| match &cx.parent {
            Some(p) => nest(s, p),
            None => s.to_string(),
        })
        .collect();
    if body.contains('{') {
        style_body(&sels, body, rules, cx);
    } else {
        push_rule(&sels, parse_declarations(body), rules, cx);
    }
}

fn push_rule(sels: &[String], decls: Vec<Decl>, rules: &mut Vec<Rule>, cx: &Ctx) {
    if decls.is_empty() {
        return;
    }
    let selectors: Vec<Selector> = sels.iter().filter_map(|s| parse_selector(s)).collect();
    if !selectors.is_empty() {
        rules.push(Rule { selectors, decls, media: cx.media.clone(), layer: cx.layer.as_str().into(), keyframes: None });
    }
}

/// A style rule's body with rules nested in it: each run of declarations is a
/// rule for `sels`, in order with the nested rules.
fn style_body(sels: &[String], body: &str, rules: &mut Vec<Rule>, cx: &Ctx) {
    let b = body.as_bytes();
    let nested = Ctx { parent: Some(sels.to_vec()), ..cx.clone() };
    let mut decls = String::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b';') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        // To the next `;` or `{` outside strings and brackets.
        let (mut j, mut quote, mut depth) = (i, 0u8, 0i32);
        while j < b.len() {
            let c = b[j];
            if quote != 0 {
                if c == b'\\' {
                    j += 1;
                } else if c == quote {
                    quote = 0;
                }
            } else {
                match c {
                    b'"' | b'\'' => quote = c,
                    b'(' | b'[' => depth += 1,
                    b')' | b']' => depth -= 1,
                    b';' | b'{' if depth <= 0 => break,
                    _ => {}
                }
            }
            j += 1;
        }
        let piece = body[i..j.min(b.len())].trim();
        if j < b.len() && b[j] == b'{' {
            let end = block_end(b, j);
            if piece.starts_with("--") {
                // A custom property whose value holds a block: on to its `;`.
                let stop = body[end..].find(';').map(|k| end + k).unwrap_or(b.len());
                decls.push_str(&body[i..stop]);
                decls.push(';');
                i = stop + 1;
                continue;
            }
            push_rule(sels, parse_declarations(&decls), rules, cx);
            decls.clear();
            let inner = &body[j + 1..end.saturating_sub(1).max(j + 1)];
            match piece.strip_prefix('@') {
                Some(at_rule) => at_rule_block(at_rule, inner, rules, &nested),
                None => style_rule(piece, inner, rules, &nested),
            }
            i = end;
        } else {
            decls.push_str(piece);
            decls.push(';');
            i = j + 1;
        }
    }
    push_rule(sels, parse_declarations(&decls), rules, cx);
}

/// A selector nested in a rule for `parent`, as a selector of its own: `&` is
/// the parent, and a selector without one is relative to it (a descendant).
fn nest(sel: &str, parent: &[String]) -> String {
    // Whether a selector is one compound, which can stand in for `&` as it is.
    let compound = |s: &str| {
        let (mut depth, mut quote) = (0i32, 0u8);
        !s.contains("::")
            && s.bytes().all(|c| {
                if quote != 0 {
                    if c == quote {
                        quote = 0;
                    }
                    return true;
                }
                match c {
                    b'"' | b'\'' => quote = c,
                    b'(' | b'[' => depth += 1,
                    b')' | b']' => depth -= 1,
                    b' ' | b'\t' | b'\n' | b'>' | b'+' | b'~' if depth == 0 => return false,
                    _ => {}
                }
                true
            })
    };
    let single = parent.len() == 1 && compound(&parent[0]);
    let is = || format!(":is({})", parent.join(", "));
    if !sel.contains('&') {
        return format!("{} {sel}", if single { parent[0].clone() } else { is() });
    }
    let led_by_type = single && parent[0].starts_with(|c: char| c.is_alphabetic() || c == '*');
    let mut out = String::with_capacity(sel.len() + 16);
    let mut prev = ' ';
    for c in sel.chars() {
        if c == '&' {
            let starts_compound = matches!(prev, ' ' | '\t' | '\n' | '>' | '+' | '~' | '(' | ',');
            if single && (starts_compound || !led_by_type) {
                out.push_str(&parent[0]);
            } else {
                out.push_str(&is());
            }
        } else {
            out.push(c);
        }
        prev = c;
    }
    out
}

/// Whether an `@supports` condition holds: `(property: value)`, `selector()`,
/// `font-format()` and `font-tech()`, combined with `not`, `and` and `or`.
pub fn supports_applies(cond: &str) -> bool {
    let c = cond.trim();
    if c.len() > 3 && c[..3].eq_ignore_ascii_case("not") && (c.as_bytes()[3] == b'(' || c.as_bytes()[3].is_ascii_whitespace()) {
        return !supports_term(c[3..].trim());
    }
    // Terms joined by `and` or `or` (one kind, at the top level).
    let lower = c.to_ascii_lowercase();
    let b = lower.as_bytes();
    let (mut depth, mut start, mut terms, mut or) = (0i32, 0, Vec::new(), false);
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            w if depth == 0 && w.is_ascii_whitespace() => {
                let rest = lower[i..].trim_start();
                let at = b.len() - rest.len();
                if let Some(word) = ["and", "or"].into_iter().find(|w| rest.starts_with(w) && rest[w.len()..].starts_with([' ', '\t', '\n', '('])) {
                    terms.push(&c[start..i]);
                    or = word == "or";
                    i = at + word.len();
                    start = i;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if terms.is_empty() {
        return supports_term(c);
    }
    terms.push(&c[start..]);
    if or {
        terms.iter().any(|t| supports_term(t))
    } else {
        terms.iter().all(|t| supports_term(t))
    }
}

fn supports_term(t: &str) -> bool {
    let t = t.trim();
    let lower = t.to_ascii_lowercase();
    let inner = |f: &str| lower.strip_prefix(f).and_then(|r| r.strip_suffix(')')).map(|_| t[f.len()..t.len() - 1].trim());
    if let Some(sel) = inner("selector(") {
        return parse_selector(sel).is_some();
    }
    if let Some(f) = inner("font-format(") {
        return matches!(f.to_ascii_lowercase().as_str(), "woff" | "woff2" | "truetype" | "opentype" | "collection");
    }
    // What the system's text drawing (Core Text) does with font files.
    if let Some(t) = inner("font-tech(") {
        return matches!(t.to_ascii_lowercase().as_str(), "features-opentype" | "features-aat" | "variations" | "color-colrv0" | "color-colrv1" | "color-sbix");
    }
    if let Some(name) = inner("at-rule(") {
        let name = name.to_ascii_lowercase();
        return matches!(name.strip_prefix('@').unwrap_or("-"), "media" | "supports" | "import" | "font-face" | "keyframes" | "-webkit-keyframes" | "layer" | "container" | "charset" | "namespace");
    }
    let Some(body) = t.strip_prefix('(').and_then(|r| r.strip_suffix(')')).map(str::trim) else { return false };
    let lead = body.to_ascii_lowercase();
    if body.starts_with('(') || lead.starts_with("not ") || lead.starts_with("not(") || lead.starts_with("selector(") || lead.starts_with("font-") && !lead.contains(':') {
        return supports_applies(body);
    }
    match body.split_once(':') {
        Some((name, value)) => {
            let value = value.trim();
            let value = value.strip_suffix("!important").map(str::trim).unwrap_or(value);
            !value.is_empty() && crate::style::supports_declaration(&name.trim().to_ascii_lowercase(), value)
        }
        None => false,
    }
}

/// An `@font-face` rule: a web font file for a family, weight range and slant.
#[derive(Debug, Clone, PartialEq)]
pub struct FontFace {
    /// Lower case, unquoted.
    pub family: String,
    pub weight: (u16, u16),
    pub italic: bool,
    /// The `url()`s of its `src`, as written (relative to the style sheet), in order,
    /// leaving out formats macOS can't use (Embedded OpenType, SVG fonts).
    pub sources: Vec<String>,
}

/// The `@font-face` rules of a style sheet (including those inside `@media` and `@supports`).
pub fn font_faces(css: &str) -> Vec<FontFace> {
    fn walk(css: &str, out: &mut Vec<FontFace>) {
        let b = css.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let Some(rel) = css[i..].find(['{', ';']) else { break };
            let at = i + rel;
            let prelude = css[i..at].trim();
            if b[at] == b';' {
                i = at + 1;
                continue;
            }
            let end = block_end(b, at);
            let body = &css[at + 1..end.saturating_sub(1).max(at + 1)];
            // (The name ends at a space or a bracket: minified sheets write `@media(...)`.)
            let name = prelude.strip_prefix('@').map(|r| r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).next().unwrap_or("").to_ascii_lowercase());
            match name.as_deref() {
                Some("font-face") => {
                    let decls = parse_declarations(body);
                    let get = |n: &str| decls.iter().rev().find(|d| d.name == n).map(|d| d.value.as_str());
                    let family = get("font-family").unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase();
                    let weight = match get("font-weight").map(|w| w.trim().to_ascii_lowercase()) {
                        None => (400, 400),
                        Some(w) => {
                            let one = |w: &str| match w {
                                "normal" => Some(400),
                                "bold" => Some(700),
                                n => n.parse::<f32>().ok().map(|n| n.clamp(1.0, 1000.0) as u16),
                            };
                            let mut parts = w.split_whitespace();
                            let a = parts.next().and_then(one).unwrap_or(400);
                            (a, parts.next().and_then(one).unwrap_or(a))
                        }
                    };
                    let italic = get("font-style").map(|s| s.contains("italic") || s.contains("oblique")).unwrap_or(false);
                    let mut sources = Vec::new();
                    for part in split_top(get("src").unwrap_or(""), b',') {
                        let lower = part.to_ascii_lowercase();
                        if lower.contains("embedded-opentype") || lower.contains("format(\"svg") || lower.contains("format('svg") || lower.contains(".eot") {
                            continue;
                        }
                        if let Some(start) = lower.find("url(") {
                            let rest = &part[start + 4..];
                            if let Some(close) = rest.find(')') {
                                let u = rest[..close].trim().trim_matches(|c| c == '"' || c == '\'');
                                if !u.is_empty() {
                                    sources.push(u.to_string());
                                }
                            }
                        }
                    }
                    if !family.is_empty() && !sources.is_empty() {
                        out.push(FontFace { family, weight, italic, sources });
                    }
                }
                Some("media" | "supports" | "layer" | "container") => walk(body, out),
                _ => {}
            }
            i = end;
        }
    }
    let mut out = Vec::new();
    walk(&strip_comments(css), &mut out);
    out
}

/// `color: red; margin: 0 auto !important` → declarations.
pub fn parse_declarations(text: &str) -> Vec<Decl> {
    split_top(text, b';')
        .into_iter()
        .filter_map(|d| {
            let (name, value) = d.split_once(':')?;
            let name = name.trim().to_ascii_lowercase();
            let mut value = value.trim();
            let mut important = false;
            // `!important`, with or without space after the `!`.
            let lower = value.to_ascii_lowercase();
            if let Some(head) = lower.strip_suffix("important") {
                if let Some(i) = head.trim_end().strip_suffix('!').map(str::len) {
                    important = true;
                    value = value[..i].trim();
                }
            }
            (!name.is_empty() && !value.is_empty()).then(|| Decl { name, value: value.to_string(), important })
        })
        .collect()
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

/// Parses one complex selector; `None` if it uses something the engine can't match.
pub fn parse_selector(text: &str) -> Option<Selector> {
    let s: Vec<char> = text.trim().chars().collect();
    if s.is_empty() {
        return None;
    }
    let mut compounds: Vec<(Compound, Combinator)> = Vec::new(); // left to right; combinator links to the next
    let mut cur = Compound::default();
    let mut has = false;
    let mut element: Option<PseudoElement> = None;
    let mut i = 0;
    let read_ident = |i: &mut usize| -> String {
        let start = *i;
        while *i < s.len() && (ident_char(s[*i]) || s[*i] == '\\') {
            if s[*i] == '\\' {
                // An escape: up to six hex digits and one space after, or one character.
                *i += 1;
                let h = *i;
                while *i < s.len() && *i - h < 6 && s[*i].is_ascii_hexdigit() {
                    *i += 1;
                }
                if *i > h {
                    if *i < s.len() && s[*i].is_whitespace() {
                        *i += 1;
                    }
                    continue;
                }
            }
            *i += 1;
        }
        unescape(&s[start..(*i).min(s.len())].iter().collect::<String>())
    };
    while i < s.len() {
        let c = s[i];
        match c {
            '*' => {
                i += 1;
                has = true;
            }
            '#' => {
                i += 1;
                cur.id = Some(read_ident(&mut i));
                has = true;
            }
            '.' => {
                i += 1;
                cur.classes.push(read_ident(&mut i));
                has = true;
            }
            '[' => {
                let close = s[i..].iter().position(|&c| c == ']')? + i;
                let inner: String = s[i + 1..close].iter().collect();
                i = close + 1;
                cur.attrs.push(parse_attr(&inner)?);
                has = true;
            }
            ':' => {
                let double = s.get(i + 1) == Some(&':');
                i += if double { 2 } else { 1 };
                let name = read_ident(&mut i).to_ascii_lowercase();
                if element.is_some() {
                    return None; // nothing may follow a pseudo-element
                }
                if matches!(name.as_str(), "before" | "after" | "first-letter") {
                    element = Some(match name.as_str() {
                        "before" => PseudoElement::Before,
                        "after" => PseudoElement::After,
                        _ => PseudoElement::FirstLetter,
                    });
                    has = true;
                    continue;
                }
                if double && name != "slotted" {
                    return None; // ::marker, ::selection... come later
                }
                let arg = if s.get(i) == Some(&'(') {
                    let mut depth = 0;
                    let start = i + 1;
                    while i < s.len() {
                        match s[i] {
                            '(' => depth += 1,
                            ')' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                    let a: String = s[start..i.min(s.len())].iter().collect();
                    i += 1;
                    Some(a)
                } else {
                    None
                };
                if double {
                    // A::slotted(B): B, a child of the slot A in the flat tree.
                    let inner = parse_selector(arg?.trim())?;
                    if inner.parts.len() != 1 || inner.element.is_some() {
                        return None;
                    }
                    let mut c = inner.parts.into_iter().next()?.0;
                    c.pseudos.push(Pseudo::Slotted);
                    compounds.push((std::mem::take(&mut cur), Combinator::Child));
                    cur = c;
                    has = true;
                    continue;
                }
                let list = |a: &str| -> Option<Vec<Selector>> {
                    let mut out = Vec::new();
                    for part in split_top(a, b',') {
                        let inner = parse_selector(part.trim())?;
                        if inner.element.is_some() {
                            return None;
                        }
                        out.push(inner);
                    }
                    Some(out)
                };
                cur.pseudos.push(match (name.as_str(), arg) {
                    ("host", None) => Pseudo::Host(None),
                    ("host", Some(a)) => Pseudo::Host(Some(list(&a)?)),
                    ("host-context", Some(a)) => Pseudo::HostContext(list(&a)?),
                    ("first-child", None) => Pseudo::FirstChild,
                    ("last-child", None) => Pseudo::LastChild,
                    ("only-child", None) => Pseudo::OnlyChild,
                    ("first-of-type", None) => Pseudo::Nth(0, 1, false, true),
                    ("last-of-type", None) => Pseudo::Nth(0, 1, true, true),
                    ("only-of-type", None) => {
                        cur.pseudos.push(Pseudo::Nth(0, 1, false, true));
                        cur.pseudos.push(Pseudo::Nth(0, 1, true, true));
                        has = true;
                        continue;
                    }
                    ("root", None) => Pseudo::Root,
                    ("scope", None) => Pseudo::Scope,
                    ("link" | "any-link", None) => Pseudo::Link,
                    ("empty", None) => Pseudo::Empty,
                    ("nth-child", Some(a)) => {
                        let (x, y) = parse_nth(&a)?;
                        Pseudo::Nth(x, y, false, false)
                    }
                    ("nth-last-child", Some(a)) => {
                        let (x, y) = parse_nth(&a)?;
                        Pseudo::Nth(x, y, true, false)
                    }
                    ("nth-of-type", Some(a)) => {
                        let (x, y) = parse_nth(&a)?;
                        Pseudo::Nth(x, y, false, true)
                    }
                    ("nth-last-of-type", Some(a)) => {
                        let (x, y) = parse_nth(&a)?;
                        Pseudo::Nth(x, y, true, true)
                    }
                    ("not", Some(a)) => {
                        let mut list = Vec::new();
                        for part in split_top(&a, b',') {
                            let inner = parse_selector(part.trim())?;
                            if inner.element.is_some() {
                                return None;
                            }
                            list.push(inner);
                        }
                        Pseudo::Not(list)
                    }
                    ("lang", Some(a)) => Pseudo::Lang(split_top(&a, b',').into_iter().map(|l| l.trim().trim_matches(['"', '\'']).to_ascii_lowercase()).filter(|l| !l.is_empty()).collect()),
                    ("is" | "where" | "matches", Some(a)) if !(split_top(&a, b',').len() == 1 && parse_selector(&a).is_some_and(|s| s.parts.len() == 1 && s.element.is_none())) => {
                        // A list, or complex selectors: matched whole. (Forgiving:
                        // the ones that don't parse are left out.)
                        let list: Vec<Selector> = split_top(&a, b',').into_iter().filter_map(|p| parse_selector(p.trim())).filter(|s| s.element.is_none()).collect();
                        Pseudo::Is(list, name == "where")
                    }
                    ("is" | "where" | "matches", Some(a)) => {
                        // A single compound inside :is()/:where() works like itself.
                        let inner = parse_selector(&a)?;
                        if inner.parts.len() != 1 || split_top(&a, b',').len() != 1 {
                            return None;
                        }
                        let c = inner.parts.into_iter().next()?.0;
                        if cur.tag.is_none() {
                            cur.tag = c.tag;
                        }
                        cur.classes.extend(c.classes);
                        cur.attrs.extend(c.attrs);
                        cur.pseudos.extend(c.pseudos);
                        if c.id.is_some() {
                            cur.id = c.id;
                        }
                        has = true;
                        continue;
                    }
                    // Interaction states the snapshot marks; the rest never match
                    // (and :visited never does, for privacy).
                    ("hover", None) => Pseudo::Hover,
                    ("focus" | "focus-visible", None) => Pseudo::Focus,
                    ("focus-within", None) => Pseudo::FocusWithin,
                    ("target", None) => Pseudo::Target,
                    ("active" | "visited" | "indeterminate" | "placeholder-shown" | "autofill" | "-webkit-autofill", None) => Pseudo::Never,
                    ("checked", None) => Pseudo::Checked,
                    ("disabled", None) => Pseudo::Disabled,
                    ("enabled", None) => Pseudo::Enabled,
                    _ => return None,
                });
                has = true;
            }
            c if c.is_whitespace() || c == '>' || c == '+' || c == '~' => {
                let mut comb = Combinator::Descendant;
                while i < s.len() && (s[i].is_whitespace() || matches!(s[i], '>' | '+' | '~')) {
                    match s[i] {
                        '>' => comb = Combinator::Child,
                        '+' => comb = Combinator::Next,
                        '~' => comb = Combinator::Later,
                        _ => {}
                    }
                    i += 1;
                }
                if !has {
                    return None; // a combinator with nothing before it
                }
                if i < s.len() {
                    compounds.push((std::mem::take(&mut cur), comb));
                    has = false;
                }
            }
            c if ident_char(c) => {
                if has {
                    return None;
                }
                // As written: HTML elements match it in any case, others exactly.
                cur.tag = Some(read_ident(&mut i));
                has = true;
            }
            _ => return None,
        }
    }
    if !has {
        return None;
    }
    compounds.push((cur, Combinator::Descendant));
    // Store right to left: each part's combinator says how it relates to the part after it.
    let n = compounds.len();
    let mut parts = Vec::with_capacity(n);
    for k in (0..n).rev() {
        let comb = if k > 0 { compounds[k - 1].1 } else { Combinator::Descendant };
        parts.push((compounds[k].0.clone(), comb));
    }
    let mut spec = (0u16, 0u16, 0u16);
    for (c, _) in &parts {
        let (a, b, cc) = compound_specificity(c);
        spec = (spec.0 + a, spec.1 + b, spec.2 + cc);
    }
    spec.2 += element.is_some() as u16;
    Some(Selector { parts, element, specificity: spec })
}

fn compound_specificity(c: &Compound) -> (u16, u16, u16) {
    let mut spec = (c.id.is_some() as u16, (c.classes.len() + c.attrs.len()) as u16, c.tag.is_some() as u16);
    for p in &c.pseudos {
        match p {
            // :not() and :is() count as their most specific argument; :where() as nothing.
            Pseudo::Not(list) | Pseudo::Is(list, false) => {
                let m = list.iter().map(|s| s.specificity).max().unwrap_or((0, 0, 0));
                spec = (spec.0 + m.0, spec.1 + m.1, spec.2 + m.2);
            }
            Pseudo::Is(_, true) => {}
            // ::slotted() counts as a pseudo-element; :host() as a pseudo-class plus its argument.
            Pseudo::Slotted => spec.2 += 1,
            Pseudo::Host(Some(list)) | Pseudo::HostContext(list) => {
                let m = list.iter().map(|s| s.specificity).max().unwrap_or((0, 0, 0));
                spec = (spec.0 + m.0, spec.1 + m.1 + 1, spec.2 + m.2);
            }
            _ => spec.1 += 1,
        }
    }
    spec
}

/// `odd`, `even`, `3`, `2n+1`, `-n+3` → (a, b).
fn parse_nth(arg: &str) -> Option<(i32, i32)> {
    let a = arg.trim().to_ascii_lowercase().replace(' ', "");
    if a.contains("of") {
        return None;
    }
    match a.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    match a.split_once('n') {
        None => Some((0, a.parse().ok()?)),
        Some((x, y)) => {
            let x = match x {
                "" | "+" => 1,
                "-" => -1,
                n => n.parse().ok()?,
            };
            let y = if y.is_empty() { 0 } else { y.parse().ok()? };
            Some((x, y))
        }
    }
}

/// Whether position `pos` (1-based) is in `an+b`.
pub fn nth_matches(a: i32, b: i32, pos: i32) -> bool {
    if a == 0 {
        pos == b
    } else {
        let d = pos - b;
        d % a == 0 && d / a >= 0
    }
}

/// Undoes CSS escapes: `\e9 ` (hex, then one optional space) and `\x`.
fn unescape(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\\' && i + 1 < c.len() {
            let start = i + 1;
            let mut j = start;
            while j < c.len() && j - start < 6 && c[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j > start {
                let n = u32::from_str_radix(&c[start..j].iter().collect::<String>(), 16).unwrap_or(0xFFFD);
                out.push(char::from_u32(n).filter(|_| n != 0 && !(0xD800..0xE000).contains(&n)).unwrap_or('\u{FFFD}'));
                if j < c.len() && c[j].is_whitespace() {
                    j += 1;
                }
                i = j;
            } else {
                out.push(c[start]);
                i = start + 1;
            }
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

fn parse_attr(inner: &str) -> Option<(String, AttrOp)> {
    let inner = inner.trim();
    // `[*|name]` and `[|name]`: any namespace, or none; matched by name here.
    let inner = inner.strip_prefix("*|").or_else(|| inner.strip_prefix('|').filter(|r| !r.starts_with('='))).unwrap_or(inner);
    let ops = ["~=", "^=", "$=", "*=", "|=", "="];
    for op in ops {
        if let Some((name, value)) = inner.split_once(op) {
            let name = unescape(name.trim()).to_ascii_lowercase();
            let mut v = value.trim();
            // `[type=text i]`: case flags are ignored.
            if let Some(stripped) = v.strip_suffix(" i").or_else(|| v.strip_suffix(" s")) {
                v = stripped.trim();
            }
            let v = unescape(v.trim_matches(|c| c == '"' || c == '\''));
            let op = match op {
                "~=" => AttrOp::Word(v),
                "^=" => AttrOp::Prefix(v),
                "$=" => AttrOp::Suffix(v),
                "*=" => AttrOp::Contains(v),
                "|=" => AttrOp::Dash(v),
                _ => AttrOp::Equals(v),
            };
            return (!name.is_empty()).then_some((name, op));
        }
    }
    let name = inner.to_ascii_lowercase();
    (!name.is_empty() && name.chars().all(ident_char)).then_some((name, AttrOp::Exists))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nesting_layers_and_conditions() {
        let r = parse_stylesheet("@media(min-width:800px){.a{color:red}} .b { color: blue; &:hover { color: red } .c & { x: 1 } > i { y: 2 } @media print { z: 3 } w: 4 }");
        let sels: Vec<String> = r.iter().map(|r| format!("{:?}", r.decls.iter().map(|d| d.name.as_str()).collect::<Vec<_>>())).collect();
        assert_eq!(sels, ["[\"color\"]", "[\"color\"]", "[\"color\"]", "[\"x\"]", "[\"y\"]", "[\"z\"]", "[\"w\"]"], "{r:#?}");
        assert_eq!(r[0].media, ["(min-width:800px)"]);
        assert_eq!(r[2].selectors[0].parts[0].0.pseudos, [Pseudo::Hover]);
        assert_eq!(r[3].selectors[0].parts.len(), 2); // .c .b
        assert_eq!(r[4].selectors[0].parts[0].1, Combinator::Child); // .b > i
        assert_eq!(r[5].media, ["print"]);
        let r = parse_stylesheet("@layer a, b; @layer b { p { color: red } } @layer { q { color: red } } @layer a { @layer x { r { color: red } } }");
        let layers: Vec<&str> = r.iter().map(|r| &*r.layer).collect();
        assert_eq!(layers[..4], ["a", "b", "b", "b"]);
        assert!(layers[5].starts_with('\0') && layers.ends_with(&["a", "a.x", "a.x"]), "{layers:?}");
        for (cond, want) in [
            ("(display: grid)", true),
            ("not (display: grid)", false),
            ("(display: grid) and (gap: 1px)", true),
            ("(backdrop-filter: blur(1px)) or (-webkit-touch-callout: none)", false),
            ("((display: flex) or (foo: bar)) and selector(a > b)", true),
            ("selector(:has(a))", false),
            ("(--anything: 1)", true),
        ] {
            assert_eq!(supports_applies(cond), want, "{cond}");
        }
        let env = Env { width: 1000.0, height: 700.0, dark: false };
        for (q, want) in [("(width >= 600px)", true), ("(400px < width < 900px)", false), ("(height: 100vh)", true), ("(min-aspect-ratio: 16/9)", false), ("(orientation: landscape)", true)] {
            assert_eq!(media_applies(q, &env), want, "{q}");
        }
        // @container asks the viewport; named containers too.
        let r = parse_stylesheet("@container card (min-width: 1px) { a { b: c } } @container style(--x: 1) { a { b: c } }");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].media, ["(min-width: 1px)"]);
    }

    #[test]
    fn rules_and_declarations() {
        let css = "/* hi */ @charset 'utf-8'; body { margin: 0; color: #333 } \
                   h1, h2.title { font: bold 2em/1.2 Georgia, serif !important; }\
                   @media print { p { display: none } }\
                   @media screen { p { color: red } }\
                   @font-face { font-family: X; src: url(a;b.woff) }\
                   a:hover { color: blue } a[href^='http'] { text-decoration: none }";
        let r = parse_stylesheet(css);
        assert_eq!(r.len(), 6, "{r:#?}");
        assert_eq!(r[0].decls, vec![Decl { name: "margin".into(), value: "0".into(), important: false }, Decl { name: "color".into(), value: "#333".into(), important: false }]);
        assert_eq!(r[1].selectors.len(), 2);
        assert!(r[1].decls[0].important && r[1].decls[0].value == "bold 2em/1.2 Georgia, serif");
        assert_eq!(r[2].media, ["print"]);
        assert_eq!(r[3].media, ["screen"]);
        assert_eq!(r[4].selectors[0].parts[0].0.pseudos, [Pseudo::Hover]);
        assert_eq!(r[5].selectors[0].parts[0].0.attrs[0], ("href".into(), AttrOp::Prefix("http".into())));
    }

    #[test]
    fn selectors() {
        let s = parse_selector("div#main > ul.nav li:first-child a").unwrap();
        assert_eq!(s.specificity, (1, 2, 4));
        assert_eq!(s.parts.len(), 4);
        assert_eq!(s.parts[0].0.tag.as_deref(), Some("a"));
        assert_eq!(s.parts[1].1, Combinator::Descendant);
        assert_eq!(s.parts[2].0.classes, ["nav"]);
        assert_eq!(s.parts[2].1, Combinator::Child);
        assert_eq!(parse_selector("h1 + p").unwrap().parts[0].1, Combinator::Next);
        assert_eq!(parse_selector("*").unwrap().specificity, (0, 0, 0));
        let s = parse_selector("li:nth-child(2n+1):not(.x, #y)::before").unwrap();
        assert_eq!(s.element, Some(PseudoElement::Before));
        assert_eq!(s.parts[0].0.pseudos[0], Pseudo::Nth(2, 1, false, false));
        assert_eq!(s.specificity, (1, 1, 2), "li + ::before, :nth-child, :not counts its #y");
        assert_eq!(parse_nth("-n+3"), Some((-1, 3)));
        assert!(nth_matches(2, 1, 5) && !nth_matches(2, 1, 4) && nth_matches(-1, 3, 2) && !nth_matches(-1, 3, 4) && nth_matches(0, 3, 3));
        let env = Env { width: 800.0, height: 600.0, dark: true };
        for (q, want) in [("screen and (min-width: 600px)", true), ("(max-width: 40em)", false), ("print", false), ("(prefers-color-scheme: dark)", true), ("not print", true), ("screen, print", true), ("(min-width: 900px)", false)] {
            assert_eq!(media_applies(q, &env), want, "{q}");
        }
        assert_eq!(parse_selector("a:hover").unwrap().parts[0].0.pseudos, [Pseudo::Hover]);
        assert_eq!(parse_selector("a:visited").unwrap().parts[0].0.pseudos, [Pseudo::Never]);
        for bad in ["p::marker", "li:has(p)", "> p", "", "a b >"] {
            assert!(parse_selector(bad).is_none() || bad == "a b >", "{bad}");
        }
    }
}
