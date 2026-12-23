//! The document tree every part of Volant works on, and the entry points
//! that build one from HTML (with the spec parser in [`crate::html5`]).

pub type NodeId = u32;

#[derive(Debug, Clone)]
pub enum Data {
    Document,
    Element { name: Box<str>, attrs: Vec<(Box<str>, String)> },
    Text(String),
    /// Kept only when parsing for scripts (which can see them), or made by scripts.
    Comment(String),
    /// `<!DOCTYPE name PUBLIC "public id" "system id">`.
    Doctype { name: Box<str>, public_id: String, system_id: String },
    /// `<?target data?>`: only scripts make these in HTML documents.
    Pi { target: Box<str>, data: String },
    /// `<![CDATA[...]]>`: only in XML documents (and made by their scripts).
    CData(String),
}

#[derive(Debug)]
pub struct Node {
    pub parent: NodeId,
    pub children: Vec<NodeId>,
    pub data: Data,
}

/// A parsed document. Nodes are stored in document order, so every node's
/// parent comes before it, which makes bottom-up passes a reverse loop.
pub struct Dom {
    pub nodes: Vec<Node>,
    /// The namespace and prefix of elements made by `createElementNS` and
    /// in XML documents. Other elements are HTML's (`<svg>` SVG's, `<math>` MathML's).
    pub ns: std::collections::HashMap<NodeId, (Option<Box<str>>, Option<Box<str>>)>,
    /// Attributes with a namespace (`setAttributeNS`, XML's prefixed ones):
    /// per element, (qualified name, namespace, prefix). Others have none.
    pub attr_ns: std::collections::HashMap<NodeId, Vec<(Box<str>, Box<str>, Option<Box<str>>)>>,
    /// Each `<template>`'s contents: a detached `#document-fragment` element
    /// holding what was parsed inside it (the template itself has no children).
    pub contents: std::collections::HashMap<NodeId, NodeId>,
    /// Changes to the tree, recorded while this is on (scripts' live ranges
    /// and mutation observers read them).
    pub log: Option<Vec<Change>>,
    /// Form controls' state apart from their markup: what was typed into
    /// them and what was checked or chosen (the attributes stay the defaults).
    pub live: std::collections::HashMap<NodeId, Live>,
    /// Shadow trees (see [`Shadow`]).
    pub shadow: Shadow,
    /// How far scripts have scrolled boxes that clip their overflow: (left, top).
    pub scroll: std::collections::HashMap<NodeId, (f32, f32)>,
    /// Bumped by scripts' changes to the tree, and to attributes: what live lists go by.
    pub version: (u32, u32),
}

/// Shadow trees. In a page's tree: each host's shadow root (a detached
/// `#shadow-root` node, like a template's contents) and each root's host.
/// In a copy composed for rendering (the flat tree, each host holding its
/// shadow tree with the slotted nodes in its slots): each node's tree scope
/// (the document's, 0, isn't stored), the scope each host's shadow tree is,
/// and slotted nodes' parents in their own tree (their host), which
/// selectors go by.
#[derive(Clone, Debug, Default)]
pub struct Shadow {
    pub roots: std::collections::HashMap<NodeId, NodeId>,
    pub hosts: std::collections::HashMap<NodeId, NodeId>,
    pub scope: std::collections::HashMap<NodeId, u32>,
    pub host_scope: std::collections::HashMap<NodeId, u32>,
    pub sel_parent: std::collections::HashMap<NodeId, NodeId>,
}

impl Shadow {
    /// A node's tree scope in a composed copy (0: the document's).
    pub fn scope_of(&self, id: NodeId) -> u32 {
        if self.scope.is_empty() { 0 } else { self.scope.get(&id).copied().unwrap_or(0) }
    }
}

/// A form control's own state, once something changed it.
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// An input's or textarea's value (its "dirty value").
    pub value: Option<String>,
    /// A checkbox's or radio button's checkedness.
    pub checked: Option<bool>,
    /// An option's selectedness.
    pub selected: Option<bool>,
}

/// One change to a document's tree.
#[derive(Clone, Debug)]
pub enum Change {
    /// `node` was taken out of `parent`, where it was child `index`, between `prev` and `next`.
    Removed { parent: NodeId, node: NodeId, index: u32, prev: Option<NodeId>, next: Option<NodeId> },
    /// `node` was put into `parent` as child `index`, between `prev` and `next`.
    Inserted { parent: NodeId, node: NodeId, index: u32, prev: Option<NodeId>, next: Option<NodeId> },
    /// An attribute was set or removed (`old` is what it was, if it was there).
    Attr { node: NodeId, name: Box<str>, old: Option<String> },
    /// A text, comment or processing instruction's data changed from `old`.
    Data { node: NodeId, old: String },
}

pub const ROOT: NodeId = 0;
/// The name of the element that stands for a document fragment.
pub const FRAGMENT: &str = "#document-fragment";
/// The name of a shadow root's node.
pub const SHADOW_ROOT: &str = "#shadow-root";

impl Dom {
    pub fn tag(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id as usize].data {
            Data::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    /// Whether a checkbox or radio button is checked (as changed, else as marked up).
    pub fn checked(&self, id: NodeId) -> bool {
        self.live.get(&id).and_then(|l| l.checked).unwrap_or_else(|| self.attr(id, "checked").is_some())
    }

    /// Whether an option is selected (as changed, else as marked up).
    pub fn selected(&self, id: NodeId) -> bool {
        self.live.get(&id).and_then(|l| l.selected).unwrap_or_else(|| self.attr(id, "selected").is_some())
    }

    /// What was typed into (or set on) an input or textarea, if anything.
    pub fn live_value(&self, id: NodeId) -> Option<&str> {
        self.live.get(&id).and_then(|l| l.value.as_deref())
    }

    pub fn attr(&self, id: NodeId, key: &str) -> Option<&str> {
        match &self.nodes[id as usize].data {
            Data::Element { attrs, .. } => attrs.iter().find(|(k, _)| &**k == key).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id as usize].children
    }

    pub fn parent(&self, id: NodeId) -> NodeId {
        self.nodes[id as usize].parent
    }

    /// The first element with this tag name, in document order.
    pub fn find(&self, tag: &str) -> Option<NodeId> {
        (0..self.nodes.len() as NodeId).find(|&i| self.tag(i) == Some(tag))
    }

    /// All text inside a node, concatenated.
    pub fn text(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.text_into(id, &mut out);
        out
    }

    fn text_into(&self, id: NodeId, out: &mut String) {
        match &self.nodes[id as usize].data {
            Data::Text(t) | Data::CData(t) => out.push_str(t),
            _ => {
                for &c in &self.nodes[id as usize].children {
                    self.text_into(c, out);
                }
            }
        }
    }
}

/// Parses a whole document for reading, as a browser with scripting off
/// would (`<noscript>` content is markup), leaving out what only scripts
/// see: comments, the doctype and `<script>` text.
pub fn parse(html: &str) -> Dom {
    crate::html5::parse(html, crate::html5::Options { scripting: false, keep_all: false })
}

/// Parses a whole document for running it: scripting on, everything kept.
pub fn parse_with_scripts(html: &str) -> Dom {
    crate::html5::parse(html, crate::html5::Options { scripting: true, keep_all: true })
}

/// A page's document for a browser with scripting off: `<noscript>` content
/// is markup, and its declarative shadow roots are attached.
pub fn parse_page_without_scripts(html: &str) -> Dom {
    let mut dom = crate::html5::parse(html, crate::html5::Options { scripting: false, keep_all: true });
    attach_declared_shadows(&mut dom);
    dom
}

/// A page's (or a frame's) document: as `parse_with_scripts`, with its
/// declarative shadow roots attached (DOMParser and XHR leave them templates).
pub fn parse_page(html: &str) -> Dom {
    let mut dom = parse_with_scripts(html);
    attach_declared_shadows(&mut dom);
    dom
}

/// Declarative shadow DOM: each `<template shadowrootmode>` becomes its
/// parent's shadow root (holding what the template held), innermost first.
/// The root keeps the template's options as attributes (`mode`,
/// `delegatesfocus`, `clonable`, `serializable`) and is marked `declarative`.
pub fn attach_declared_shadows(dom: &mut Dom) {
    attach_declared_shadows_from(dom, 0)
}

/// The same for the nodes from `from` on (what `setHTMLUnsafe` just parsed).
pub fn attach_declared_shadows_from(dom: &mut Dom, from: NodeId) {
    const HOSTS: [&str; 18] = ["article", "aside", "blockquote", "body", "div", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header", "main", "nav", "p", "section", "span"];
    let n = dom.nodes.len() as NodeId;
    // (In document order: of repeated templates the first one wins.)
    for t in from..n {
        if dom.tag(t) != Some("template") {
            continue;
        }
        let Some(mode) = dom.attr(t, "shadowrootmode").map(|m| m.to_ascii_lowercase()).filter(|m| m == "open" || m == "closed") else { continue };
        let host = dom.parent(t);
        let ok = host != t
            && dom.tag(host).is_some_and(|h| !h.starts_with('#') && (HOSTS.contains(&h) || (h.contains('-') && h.starts_with(|c: char| c.is_ascii_lowercase()))))
            && !dom.shadow.roots.contains_key(&host);
        if !ok {
            continue;
        }
        let mut attrs: Vec<(Box<str>, String)> = vec![("mode".into(), mode), ("declarative".into(), String::new())];
        for (from, to) in [("shadowrootdelegatesfocus", "delegatesfocus"), ("shadowrootclonable", "clonable"), ("shadowrootserializable", "serializable")] {
            if dom.attr(t, from).is_some() {
                attrs.push((to.into(), String::new()));
            }
        }
        if dom.attr(t, "shadowrootslotassignment").is_some_and(|v| v.eq_ignore_ascii_case("manual")) {
            attrs.push(("slotassignment".into(), "manual".into()));
        }
        let root = dom.nodes.len() as NodeId;
        dom.nodes.push(Node { parent: root, children: Vec::new(), data: Data::Element { name: SHADOW_ROOT.into(), attrs } });
        let kids = match dom.contents.remove(&t) {
            Some(frag) => std::mem::take(&mut dom.nodes[frag as usize].children),
            None => std::mem::take(&mut dom.nodes[t as usize].children),
        };
        for &k in &kids {
            dom.nodes[k as usize].parent = root;
        }
        dom.nodes[root as usize].children = kids;
        dom.nodes[host as usize].children.retain(|&c| c != t);
        dom.nodes[t as usize].parent = t;
        dom.shadow.roots.insert(host, root);
        dom.shadow.hosts.insert(root, host);
    }
}

/// Parses `html` as the content of an element named `context` (in namespace
/// `ns`, HTML when None), as `innerHTML` does: the nodes are the root's children.
pub fn parse_fragment(html: &str, context: &str, ns: Option<&str>) -> Dom {
    crate::html5::parse_fragment(html, context, ns, crate::html5::Options { scripting: true, keep_all: true })
}

fn memchr(needle: u8, hay: &[u8]) -> Option<usize> {
    hay.iter().position(|&b| b == needle)
}

pub fn decode_into(s: &str, out: &mut String) {
    let bytes = s.as_bytes();
    let mut last = 0;
    let mut i = 0;
    while let Some(p) = memchr(b'&', &bytes[i..]) {
        let amp = i + p;
        out.push_str(&s[last..amp]);
        let semi = bytes[amp + 1..bytes.len().min(amp + 34)].iter().position(|&b| b == b';').map(|q| q + amp + 1);
        let mut decoded = false;
        if let Some(semi) = semi {
            let name = &s[amp + 1..semi];
            if let Some(num) = name.strip_prefix('#') {
                let v = if let Some(h) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) { u32::from_str_radix(h, 16).ok() } else { num.parse().ok() };
                if let Some(c) = v.and_then(|v| char::from_u32(if v == 0 { 0xfffd } else { v })) {
                    out.push(c);
                    decoded = true;
                }
            } else if let Some(v) = crate::entities::named(name) {
                out.push_str(v);
                decoded = true;
            }
            if decoded {
                last = semi + 1;
                i = last;
                continue;
            }
        }
        out.push('&');
        last = amp + 1;
        i = last;
    }
    out.push_str(&s[last..]);
}

/// Escapes text for HTML output.
pub fn escape_into(s: &str, out: &mut String, attr: bool) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(d: &Dom, id: NodeId, out: &mut String) {
        match &d.nodes[id as usize].data {
            Data::Text(t) => out.push_str(t),
            Data::Element { name, .. } => {
                out.push('(');
                out.push_str(name);
                for &c in d.children(id) {
                    out.push(' ');
                    outline(d, c, out);
                }
                out.push(')');
            }
            Data::Document => {
                for &c in d.children(id) {
                    outline(d, c, out);
                }
            }
            Data::Comment(t) => out.push_str(&format!("<!--{t}-->")),
            Data::Doctype { name, .. } => out.push_str(&format!("<!DOCTYPE {name}>")),
            Data::Pi { .. } | Data::CData(_) => {}
        }
    }

    /// The body's content as `(tag children)` lists.
    fn shape(html: &str) -> String {
        let d = parse(html);
        let mut s = String::new();
        for &c in d.children(d.find("body").unwrap()) {
            outline(&d, c, &mut s);
        }
        s
    }

    #[test]
    fn implied_end_tags() {
        assert_eq!(shape("<p>a<p>b"), "(p a)(p b)");
        assert_eq!(shape("<ul><li>a<li>b</ul>"), "(ul (li a) (li b))");
        assert_eq!(shape("<p>a<div>b</div>"), "(p a)(div b)");
        assert_eq!(shape("<table><tr><td>1<td>2<tr><td>3</table>"), "(table (tbody (tr (td 1) (td 2)) (tr (td 3))))");
        assert_eq!(shape("<b>x</i>y</b>"), "(b xy)");
    }

    #[test]
    fn raw_text_entities_and_attrs() {
        let d = parse(r#"<title>A &amp; B</title><script>if (a<b) {}</script><img src=x.png alt='hi "there"'><a href="/p?a=1&amp;b=2">l</a><!-- <p>no</p> -->&#x1F600;&copy;&bogus;"#);
        assert_eq!(d.text(d.find("title").unwrap()), "A & B");
        assert_eq!(d.attr(d.find("img").unwrap(), "alt"), Some("hi \"there\""));
        assert_eq!(d.attr(d.find("a").unwrap(), "href"), Some("/p?a=1&b=2"));
        assert!(d.find("p").is_none());
        assert_eq!(d.text(ROOT), "A & Bl😀©&bogus;");
    }

    #[test]
    fn garbage_does_not_panic() {
        for s in ["<", "<<>>", "</", "<a", "<a href=", "<a href=\"", "&", "&#", "&#xZZ;", "<p></p></p></div>", "<!doctype", "<!--", "<script>", "é<é>"] {
            let _ = parse(s);
        }
    }
}
