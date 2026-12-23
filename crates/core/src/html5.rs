//! An HTML parser that follows the WHATWG HTML standard's parsing
//! algorithm (13.2): the tokenizer in [`tok`], and here the tree builder
//! with every insertion mode, the list of active formatting elements and
//! the adoption agency algorithm, foster parenting, templates, foreign
//! content (SVG and MathML, with their name adjustments), and fragment
//! parsing for `innerHTML`. It builds the same [`Dom`] the rest of the
//! engine reads, with nodes renumbered into document order at the end.

mod tok;

use crate::html::{Data, Dom, Node, NodeId, FRAGMENT, ROOT};
use tok::{State, Token, Tokenizer};

pub const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
pub const SVG_NS: &str = "http://www.w3.org/2000/svg";
pub const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ns {
    Html,
    Svg,
    Math,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

#[derive(Clone, Debug)]
struct Tag {
    name: String,
    attrs: Vec<(String, String)>,
    self_closing: bool,
}

#[derive(Clone)]
enum Fmt {
    Marker,
    El(NodeId, Tag),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Default,
    ListItem,
    Button,
    Table,
}

/// Options for a parse.
#[derive(Clone, Copy)]
pub struct Options {
    /// Scripting is on: `<noscript>` is raw text.
    pub scripting: bool,
    /// Keep what only scripts see: comments, the doctype, `<script>` text.
    pub keep_all: bool,
}

struct Tb<'a> {
    dom: Dom,
    ns: Vec<Ns>,
    tok: Tokenizer<'a>,
    mode: Mode,
    orig: Mode,
    templates: Vec<Mode>,
    open: Vec<NodeId>,
    fmt: Vec<Fmt>,
    head: Option<NodeId>,
    form: Option<NodeId>,
    opts: Options,
    frameset_ok: bool,
    foster: bool,
    quirks: bool,
    table_text: String,
    skip_lf: bool,
    context: Option<NodeId>,
    stopped: bool,
    /// A processing instruction on its way in: it goes wherever a comment would.
    pi: Option<(String, String)>,
}

const SPECIAL: &[&str] = &[
    "address", "applet", "area", "article", "aside", "base", "basefont", "bgsound", "blockquote", "body", "br", "button", "caption", "center", "col", "colgroup",
    "dd", "details", "dir", "div", "dl", "dt", "embed", "fieldset", "figcaption", "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5",
    "h6", "head", "header", "hgroup", "hr", "html", "iframe", "img", "input", "keygen", "li", "link", "listing", "main", "marquee", "menu", "meta", "nav",
    "noembed", "noframes", "noscript", "object", "ol", "p", "param", "plaintext", "pre", "script", "search", "section", "select", "source", "style", "summary",
    "table", "tbody", "td", "template", "textarea", "tfoot", "th", "thead", "title", "tr", "track", "ul", "wbr", "xmp",
];

const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

const SVG_TAGS: &[(&str, &str)] = &[
    ("altglyph", "altGlyph"), ("altglyphdef", "altGlyphDef"), ("altglyphitem", "altGlyphItem"), ("animatecolor", "animateColor"), ("animatemotion", "animateMotion"),
    ("animatetransform", "animateTransform"), ("clippath", "clipPath"), ("feblend", "feBlend"), ("fecolormatrix", "feColorMatrix"),
    ("fecomponenttransfer", "feComponentTransfer"), ("fecomposite", "feComposite"), ("feconvolvematrix", "feConvolveMatrix"),
    ("fediffuselighting", "feDiffuseLighting"), ("fedisplacementmap", "feDisplacementMap"), ("fedistantlight", "feDistantLight"),
    ("fedropshadow", "feDropShadow"), ("feflood", "feFlood"), ("fefunca", "feFuncA"), ("fefuncb", "feFuncB"), ("fefuncg", "feFuncG"), ("fefuncr", "feFuncR"),
    ("fegaussianblur", "feGaussianBlur"), ("feimage", "feImage"), ("femerge", "feMerge"), ("femergenode", "feMergeNode"), ("femorphology", "feMorphology"),
    ("feoffset", "feOffset"), ("fepointlight", "fePointLight"), ("fespecularlighting", "feSpecularLighting"), ("fespotlight", "feSpotLight"),
    ("fetile", "feTile"), ("feturbulence", "feTurbulence"), ("foreignobject", "foreignObject"), ("glyphref", "glyphRef"), ("lineargradient", "linearGradient"),
    ("radialgradient", "radialGradient"), ("textpath", "textPath"),
];

const SVG_ATTRS: &[(&str, &str)] = &[
    ("attributename", "attributeName"), ("attributetype", "attributeType"), ("basefrequency", "baseFrequency"), ("baseprofile", "baseProfile"),
    ("calcmode", "calcMode"), ("clippathunits", "clipPathUnits"), ("diffuseconstant", "diffuseConstant"), ("edgemode", "edgeMode"),
    ("filterunits", "filterUnits"), ("glyphref", "glyphRef"), ("gradienttransform", "gradientTransform"), ("gradientunits", "gradientUnits"),
    ("kernelmatrix", "kernelMatrix"), ("kernelunitlength", "kernelUnitLength"), ("keypoints", "keyPoints"), ("keysplines", "keySplines"),
    ("keytimes", "keyTimes"), ("lengthadjust", "lengthAdjust"), ("limitingconeangle", "limitingConeAngle"), ("markerheight", "markerHeight"),
    ("markerunits", "markerUnits"), ("markerwidth", "markerWidth"), ("maskcontentunits", "maskContentUnits"), ("maskunits", "maskUnits"),
    ("numoctaves", "numOctaves"), ("pathlength", "pathLength"), ("patterncontentunits", "patternContentUnits"), ("patterntransform", "patternTransform"),
    ("patternunits", "patternUnits"), ("pointsatx", "pointsAtX"), ("pointsaty", "pointsAtY"), ("pointsatz", "pointsAtZ"), ("preservealpha", "preserveAlpha"),
    ("preserveaspectratio", "preserveAspectRatio"), ("primitiveunits", "primitiveUnits"), ("refx", "refX"), ("refy", "refY"), ("repeatcount", "repeatCount"),
    ("repeatdur", "repeatDur"), ("requiredextensions", "requiredExtensions"), ("requiredfeatures", "requiredFeatures"), ("specularconstant", "specularConstant"),
    ("specularexponent", "specularExponent"), ("spreadmethod", "spreadMethod"), ("startoffset", "startOffset"), ("stddeviation", "stdDeviation"),
    ("stitchtiles", "stitchTiles"), ("surfacescale", "surfaceScale"), ("systemlanguage", "systemLanguage"), ("tablevalues", "tableValues"),
    ("targetx", "targetX"), ("targety", "targetY"), ("textlength", "textLength"), ("viewbox", "viewBox"), ("viewtarget", "viewTarget"),
    ("xchannelselector", "xChannelSelector"), ("ychannelselector", "yChannelSelector"), ("zoomandpan", "zoomAndPan"),
];

/// Start tags that leave foreign content for HTML.
const BREAKOUT: &[&str] = &[
    "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em", "embed", "h1", "h2", "h3", "h4", "h5", "h6", "head", "hr", "i",
    "img", "li", "listing", "menu", "meta", "nobr", "ol", "p", "pre", "ruby", "s", "small", "span", "strong", "strike", "sub", "sup", "table", "tt", "u", "ul",
    "var",
];

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}

/// The whitespace a run starts with, and the rest.
fn split_ws(s: &str) -> (&str, &str) {
    let n = s.find(|c: char| !is_ws(c)).unwrap_or(s.len());
    s.split_at(n)
}

fn attr<'b>(t: &'b Tag, name: &str) -> Option<&'b str> {
    t.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// Parses a whole document.
pub fn parse(src: &str, opts: Options) -> Dom {
    let text = normalize(src);
    let mut tb = Tb::new(&text, opts);
    tb.run();
    tb.finish(false)
}

/// Parses `src` as `innerHTML` of an element named `context` (in the given
/// namespace, HTML when None): the nodes it makes are the document's children.
pub fn parse_fragment(src: &str, context: &str, context_ns: Option<&str>, opts: Options) -> Dom {
    let text = normalize(src);
    let mut tb = Tb::new(&text, opts);
    let ns = match context_ns {
        Some(SVG_NS) => Ns::Svg,
        Some(MATHML_NS) => Ns::Math,
        _ => Ns::Html,
    };
    let ctx = tb.create(context, &[], ns);
    tb.context = Some(ctx);
    if ns == Ns::Html {
        tb.tok.state = match context {
            "title" | "textarea" => State::Rcdata,
            "style" | "xmp" | "iframe" | "noembed" | "noframes" => State::Rawtext,
            "noscript" if opts.scripting => State::Rawtext,
            "script" => State::ScriptData,
            "plaintext" => State::Plaintext,
            _ => State::Data,
        };
    }
    let root = tb.create("html", &[], Ns::Html);
    tb.append(ROOT, root);
    tb.open.push(root);
    if ns == Ns::Html && context == "template" {
        tb.templates.push(Mode::InTemplate);
    }
    tb.reset_mode();
    tb.run();
    tb.finish(true)
}

/// Newlines as the parser sees them: CR LF and lone CRs become LF.
fn normalize(src: &str) -> std::borrow::Cow<'_, str> {
    if src.contains('\r') {
        std::borrow::Cow::Owned(src.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(src)
    }
}

impl<'a> Tb<'a> {
    fn new(src: &'a str, opts: Options) -> Self {
        let dom = Dom { nodes: vec![Node { parent: ROOT, children: Vec::new(), data: Data::Document }], ns: Default::default(), attr_ns: Default::default(), contents: Default::default(), log: None, live: Default::default(), shadow: Default::default(), scroll: Default::default(), version: (0, 0) };
        Tb {
            dom,
            ns: vec![Ns::Html],
            tok: Tokenizer::new(src),
            mode: Mode::Initial,
            orig: Mode::Initial,
            templates: Vec::new(),
            open: Vec::new(),
            fmt: Vec::new(),
            head: None,
            form: None,
            opts,
            frameset_ok: true,
            foster: false,
            quirks: false,
            table_text: String::new(),
            skip_lf: false,
            context: None,
            stopped: false,
            pi: None,
        }
    }

    // ------------------------------------------------------------ the tree

    fn name(&self, id: NodeId) -> &str {
        match &self.dom.nodes[id as usize].data {
            Data::Element { name, .. } => name,
            _ => "",
        }
    }

    fn is(&self, id: NodeId, name: &str) -> bool {
        self.ns[id as usize] == Ns::Html && self.name(id) == name
    }

    fn is_one_of(&self, id: NodeId, names: &[&str]) -> bool {
        self.ns[id as usize] == Ns::Html && names.contains(&self.name(id))
    }

    fn special(&self, id: NodeId) -> bool {
        match self.ns[id as usize] {
            Ns::Html => SPECIAL.contains(&self.name(id)),
            Ns::Math => matches!(self.name(id), "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml"),
            Ns::Svg => matches!(self.name(id), "foreignObject" | "desc" | "title"),
        }
    }

    fn current(&self) -> Option<NodeId> {
        self.open.last().copied()
    }

    fn current_is(&self, name: &str) -> bool {
        self.current().is_some_and(|c| self.is(c, name))
    }

    fn adjusted_current(&self) -> Option<NodeId> {
        match self.context {
            Some(ctx) if self.open.len() == 1 => Some(ctx),
            _ => self.current(),
        }
    }

    fn create(&mut self, name: &str, attrs: &[(String, String)], ns: Ns) -> NodeId {
        self.create_owned(name.into(), attrs.to_vec(), ns)
    }

    /// A new element (not yet in the tree) that takes the token's strings.
    fn create_owned(&mut self, name: Box<str>, attrs: Vec<(String, String)>, ns: Ns) -> NodeId {
        let id = self.dom.nodes.len() as NodeId;
        let mut list: Vec<(Box<str>, String)> = Vec::with_capacity(attrs.len());
        let mut named: Vec<(Box<str>, Box<str>, Option<Box<str>>)> = Vec::new();
        for (k, v) in attrs {
            if ns == Ns::Html {
                list.push((k.into_boxed_str(), v));
                continue;
            }
            let mut key = k.as_str();
            if ns == Ns::Svg {
                if let Some((_, fixed)) = SVG_ATTRS.iter().find(|(l, _)| *l == key) {
                    key = fixed;
                }
            } else if key == "definitionurl" {
                key = "definitionURL";
            }
            let foreign = match key {
                "xlink:actuate" | "xlink:arcrole" | "xlink:href" | "xlink:role" | "xlink:show" | "xlink:title" | "xlink:type" => Some((XLINK_NS, Some("xlink"))),
                "xml:lang" | "xml:space" => Some((XML_NS, Some("xml"))),
                "xmlns" => Some((XMLNS_NS, None)),
                "xmlns:xlink" => Some((XMLNS_NS, Some("xmlns"))),
                _ => None,
            };
            if let Some((n, p)) = foreign {
                named.push((key.into(), n.into(), p.map(Into::into)));
            }
            list.push((key.into(), v));
        }
        self.dom.nodes.push(Node { parent: id, children: Vec::new(), data: Data::Element { name, attrs: list } });
        self.ns.push(ns);
        match ns {
            Ns::Html => {}
            Ns::Svg => {
                self.dom.ns.insert(id, (Some(SVG_NS.into()), None));
            }
            Ns::Math => {
                self.dom.ns.insert(id, (Some(MATHML_NS.into()), None));
            }
        }
        if !named.is_empty() {
            self.dom.attr_ns.insert(id, named);
        }
        id
    }

    fn new_node(&mut self, data: Data) -> NodeId {
        let id = self.dom.nodes.len() as NodeId;
        self.dom.nodes.push(Node { parent: id, children: Vec::new(), data });
        self.ns.push(Ns::Html);
        id
    }

    fn detach(&mut self, id: NodeId) {
        let p = self.dom.nodes[id as usize].parent;
        if p != id {
            self.dom.nodes[p as usize].children.retain(|&c| c != id);
            self.dom.nodes[id as usize].parent = id;
        }
    }

    fn append(&mut self, parent: NodeId, id: NodeId) {
        self.detach(id);
        self.dom.nodes[id as usize].parent = parent;
        self.dom.nodes[parent as usize].children.push(id);
    }

    fn insert_at(&mut self, (parent, before): (NodeId, Option<NodeId>), id: NodeId) {
        self.detach(id);
        self.dom.nodes[id as usize].parent = parent;
        let kids = &mut self.dom.nodes[parent as usize].children;
        match before.and_then(|b| kids.iter().position(|&c| c == b)) {
            Some(i) => kids.insert(i, id),
            None => kids.push(id),
        }
    }

    /// Where a new node goes (13.2.6.1), the target being the current node
    /// unless given: foster parenting moves it out of tables.
    fn place(&self, target: Option<NodeId>) -> (NodeId, Option<NodeId>) {
        let target = target.or(self.current()).unwrap_or(ROOT);
        if self.foster && self.is_one_of(target, &["table", "tbody", "tfoot", "thead", "tr"]) {
            let last_template = self.open.iter().rposition(|&n| self.is(n, "template"));
            let last_table = self.open.iter().rposition(|&n| self.is(n, "table"));
            if let Some(t) = last_template {
                if last_table.is_none_or(|tb| t > tb) {
                    return (self.open[t], None);
                }
            }
            let Some(tb) = last_table else { return (self.open[0], None) };
            let table = self.open[tb];
            let p = self.dom.nodes[table as usize].parent;
            if p != table {
                return (p, Some(table));
            }
            return (self.open[tb - 1], None);
        }
        (target, None)
    }

    fn insert_element(&mut self, t: Tag, ns: Ns) -> NodeId {
        let name = match ns {
            Ns::Svg => match SVG_TAGS.iter().find(|(l, _)| *l == t.name) {
                Some((_, fixed)) => (*fixed).into(),
                None => t.name.into_boxed_str(),
            },
            _ => t.name.into_boxed_str(),
        };
        let place = self.place(None);
        let id = self.create_owned(name, t.attrs, ns);
        self.insert_at(place, id);
        self.open.push(id);
        id
    }

    fn insert_html(&mut self, t: Tag) -> NodeId {
        self.insert_element(t, Ns::Html)
    }

    fn insert_named(&mut self, name: &str) -> NodeId {
        self.insert_html(Tag { name: name.into(), attrs: Vec::new(), self_closing: false })
    }

    fn insert_chars(&mut self, s: &str) {
        self.insert_text(std::borrow::Cow::Borrowed(s));
    }

    /// Text at the insertion point, joining a text node just before it.
    fn insert_text(&mut self, s: std::borrow::Cow<'_, str>) {
        if s.is_empty() {
            return;
        }
        let (parent, before) = self.place(None);
        if parent == ROOT && matches!(self.dom.nodes[ROOT as usize].data, Data::Document) {
            return;
        }
        if !self.opts.keep_all && self.is(parent, "script") {
            return;
        }
        let kids = &self.dom.nodes[parent as usize].children;
        let prev = match before {
            Some(b) => kids.iter().position(|&c| c == b).and_then(|i| i.checked_sub(1)).map(|i| kids[i]),
            None => kids.last().copied(),
        };
        if let Some(p) = prev {
            if let Data::Text(t) = &mut self.dom.nodes[p as usize].data {
                t.push_str(&s);
                return;
            }
        }
        let id = self.new_node(Data::Text(s.into_owned()));
        self.insert_at((parent, before), id);
    }

    fn insert_comment(&mut self, s: String, at: Option<(NodeId, Option<NodeId>)>) {
        let pi = self.pi.take();
        if !self.opts.keep_all {
            return;
        }
        let place = at.unwrap_or_else(|| self.place(None));
        let data = match pi {
            Some((target, data)) => Data::Pi { target: target.into(), data },
            None => Data::Comment(s),
        };
        let id = self.new_node(data);
        self.insert_at(place, id);
    }

    fn pop(&mut self) -> Option<NodeId> {
        self.open.pop()
    }

    /// Pops until an HTML element named one of `names` has been popped.
    fn pop_until(&mut self, names: &[&str]) {
        while let Some(n) = self.open.pop() {
            if self.is_one_of(n, names) {
                break;
            }
        }
    }

    fn remove_from_stack(&mut self, id: NodeId) {
        if let Some(i) = self.open.iter().rposition(|&n| n == id) {
            self.open.remove(i);
        }
    }

    fn in_scope_by(&self, pred: impl Fn(NodeId) -> bool, scope: Scope) -> bool {
        for &n in self.open.iter().rev() {
            if pred(n) {
                return true;
            }
            let ns = self.ns[n as usize];
            let name = self.name(n);
            let boundary = match scope {
                Scope::Table => ns == Ns::Html && matches!(name, "html" | "table" | "template"),
                _ => {
                    let base = match ns {
                        Ns::Html => matches!(name, "applet" | "caption" | "html" | "table" | "td" | "th" | "marquee" | "object" | "template"),
                        Ns::Math => matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml"),
                        Ns::Svg => matches!(name, "foreignObject" | "desc" | "title"),
                    };
                    base || (scope == Scope::ListItem && ns == Ns::Html && matches!(name, "ol" | "ul")) || (scope == Scope::Button && ns == Ns::Html && name == "button")
                }
            };
            if boundary {
                return false;
            }
        }
        false
    }

    fn in_scope(&self, name: &str, scope: Scope) -> bool {
        self.in_scope_by(|n| self.is(n, name), scope)
    }

    fn generate_implied_end(&mut self, except: Option<&str>) {
        while let Some(c) = self.current() {
            if self.is_one_of(c, &["dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc"]) && except.is_none_or(|e| !self.is(c, e)) {
                self.pop();
            } else {
                break;
            }
        }
    }

    fn generate_all_implied_end(&mut self) {
        while let Some(c) = self.current() {
            if self.is_one_of(c, &["caption", "colgroup", "dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc", "tbody", "td", "tfoot", "th", "thead", "tr"]) {
                self.pop();
            } else {
                break;
            }
        }
    }

    fn close_p(&mut self) {
        if self.in_scope("p", Scope::Button) {
            self.generate_implied_end(Some("p"));
            self.pop_until(&["p"]);
        }
    }

    /// The fragment being parsed is the content of an HTML element named `name`.
    fn context_is(&self, name: &str) -> bool {
        self.context.is_some_and(|c| self.is(c, name))
    }

    /// A template is open (or is the context of the fragment being parsed).
    fn template_open(&self) -> bool {
        !self.templates.is_empty() || self.open.iter().any(|&n| self.is(n, "template"))
    }

    // ---------------------------------------- active formatting elements

    fn push_fmt(&mut self, id: NodeId, t: Tag) {
        let mut same = Vec::new();
        for (i, f) in self.fmt.iter().enumerate().rev() {
            match f {
                Fmt::Marker => break,
                Fmt::El(_, o) => {
                    if o.name == t.name && o.attrs.len() == t.attrs.len() && o.attrs.iter().all(|a| t.attrs.contains(a)) {
                        same.push(i);
                    }
                }
            }
        }
        if same.len() >= 3 {
            self.fmt.remove(*same.last().unwrap());
        }
        self.fmt.push(Fmt::El(id, t));
    }

    fn reconstruct_fmt(&mut self) {
        let open_or_marker = |tb: &Self, i: usize| match &tb.fmt[i] {
            Fmt::Marker => true,
            Fmt::El(n, _) => tb.open.contains(n),
        };
        if self.fmt.is_empty() || open_or_marker(self, self.fmt.len() - 1) {
            return;
        }
        let mut i = self.fmt.len() - 1;
        while i > 0 && !open_or_marker(self, i - 1) {
            i -= 1;
        }
        for j in i..self.fmt.len() {
            let Fmt::El(_, t) = self.fmt[j].clone() else { continue };
            let id = self.insert_html(t.clone());
            self.fmt[j] = Fmt::El(id, t);
        }
    }

    fn clear_fmt_to_marker(&mut self) {
        while let Some(f) = self.fmt.pop() {
            if matches!(f, Fmt::Marker) {
                break;
            }
        }
    }

    fn fmt_index(&self, id: NodeId) -> Option<usize> {
        self.fmt.iter().position(|f| matches!(f, Fmt::El(n, _) if *n == id))
    }

    /// The adoption agency algorithm (13.2.6.4.7, "any other end tag" when false).
    fn adoption(&mut self, subject: &str) -> bool {
        if let Some(c) = self.current() {
            if self.is(c, subject) && self.fmt_index(c).is_none() {
                self.pop();
                return true;
            }
        }
        for _ in 0..8 {
            let mut fe_at = None;
            for (i, f) in self.fmt.iter().enumerate().rev() {
                match f {
                    Fmt::Marker => break,
                    Fmt::El(n, _) if self.is(*n, subject) => {
                        fe_at = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let Some(fe_at) = fe_at else { return false };
            let Fmt::El(fe, fe_tag) = self.fmt[fe_at].clone() else { return false };
            let Some(fe_pos) = self.open.iter().position(|&n| n == fe) else {
                self.fmt.remove(fe_at);
                return true;
            };
            if !self.in_scope_by(|n| n == fe, Scope::Default) {
                return true;
            }
            let Some(fb_pos) = (fe_pos + 1..self.open.len()).find(|&i| self.special(self.open[i])) else {
                self.open.truncate(fe_pos);
                self.fmt.remove(fe_at);
                return true;
            };
            let fb = self.open[fb_pos];
            let common = self.open[fe_pos - 1];
            let mut bookmark = fe_at;
            let mut node_pos = fb_pos;
            let mut last = fb;
            let mut inner = 0;
            loop {
                inner += 1;
                node_pos -= 1;
                let node = self.open[node_pos];
                if node == fe {
                    break;
                }
                let mut at = self.fmt_index(node);
                if inner > 3 {
                    if let Some(i) = at {
                        self.fmt.remove(i);
                        if i < bookmark {
                            bookmark -= 1;
                        }
                        at = None;
                    }
                }
                let Some(i) = at else {
                    self.open.remove(node_pos);
                    continue;
                };
                let Fmt::El(_, t) = self.fmt[i].clone() else { unreachable!() };
                let new = self.create(&t.name, &t.attrs, Ns::Html);
                self.fmt[i] = Fmt::El(new, t);
                self.open[node_pos] = new;
                if last == fb {
                    bookmark = i + 1;
                }
                self.append(new, last);
                last = new;
            }
            let place = {
                let saved = self.foster;
                let p = if self.is_one_of(common, &["table", "tbody", "tfoot", "thead", "tr"]) {
                    let tb = Tb::place_foster(self, common);
                    tb
                } else {
                    (common, None)
                };
                self.foster = saved;
                p
            };
            self.insert_at(place, last);
            let new = self.create(&fe_tag.name, &fe_tag.attrs, Ns::Html);
            let kids = std::mem::take(&mut self.dom.nodes[fb as usize].children);
            for &k in &kids {
                self.dom.nodes[k as usize].parent = new;
            }
            self.dom.nodes[new as usize].children = kids;
            self.append(fb, new);
            let old_at = self.fmt_index(fe).unwrap_or(fe_at);
            self.fmt.remove(old_at);
            if old_at < bookmark {
                bookmark -= 1;
            }
            self.fmt.insert(bookmark.min(self.fmt.len()), Fmt::El(new, fe_tag.clone()));
            self.remove_from_stack(fe);
            let fb_now = self.open.iter().position(|&n| n == fb).unwrap_or(self.open.len() - 1);
            self.open.insert(fb_now + 1, new);
        }
        true
    }

    /// Foster parenting's place for a node whose target is a table part.
    fn place_foster(&self, target: NodeId) -> (NodeId, Option<NodeId>) {
        let last_template = self.open.iter().rposition(|&n| self.is(n, "template"));
        let last_table = self.open.iter().rposition(|&n| self.is(n, "table"));
        if let Some(t) = last_template {
            if last_table.is_none_or(|tb| t > tb) {
                return (self.open[t], None);
            }
        }
        let Some(tb) = last_table else { return (self.open.first().copied().unwrap_or(target), None) };
        let table = self.open[tb];
        let p = self.dom.nodes[table as usize].parent;
        if p != table {
            return (p, Some(table));
        }
        (self.open[tb - 1], None)
    }

    fn reset_mode(&mut self) {
        for i in (0..self.open.len()).rev() {
            let last = i == 0;
            let node = if last { self.context.unwrap_or(self.open[0]) } else { self.open[i] };
            if self.ns[node as usize] != Ns::Html {
                if last {
                    self.mode = Mode::InBody;
                    return;
                }
                continue;
            }
            let m = match self.name(node) {
                "td" | "th" if !last => Mode::InCell,
                "tr" => Mode::InRow,
                "tbody" | "thead" | "tfoot" => Mode::InTableBody,
                "caption" => Mode::InCaption,
                "colgroup" => Mode::InColumnGroup,
                "table" => Mode::InTable,
                "template" => *self.templates.last().unwrap_or(&Mode::InBody),
                "head" if !last => Mode::InHead,
                "body" => Mode::InBody,
                "frameset" => Mode::InFrameset,
                "html" => {
                    if self.head.is_none() {
                        Mode::BeforeHead
                    } else {
                        Mode::AfterHead
                    }
                }
                _ if last => Mode::InBody,
                _ => continue,
            };
            self.mode = m;
            return;
        }
        self.mode = Mode::InBody;
    }

    // ------------------------------------------------------------ driving

    fn run(&mut self) {
        while !self.stopped {
            self.tok.cdata_ok = self.adjusted_current().is_some_and(|n| self.ns[n as usize] != Ns::Html);
            let t = self.tok.next();
            let t = match t {
                Token::Chars(s) if self.skip_lf => {
                    self.skip_lf = false;
                    match s.strip_prefix('\n') {
                        Some("") => continue,
                        Some(r) => Token::Chars(r.to_string()),
                        None => Token::Chars(s),
                    }
                }
                Token::Pi { target, data } => {
                    self.skip_lf = false;
                    self.pi = Some((target, data));
                    Token::Comment(String::new())
                }
                t => {
                    self.skip_lf = false;
                    self.pi = None;
                    t
                }
            };
            let eof = t == Token::Eof;
            self.dispatch(t);
            if eof {
                break;
            }
        }
    }

    fn mathml_text_point(&self, n: NodeId) -> bool {
        self.ns[n as usize] == Ns::Math && matches!(self.name(n), "mi" | "mo" | "mn" | "ms" | "mtext")
    }

    fn html_point(&self, n: NodeId) -> bool {
        match self.ns[n as usize] {
            Ns::Math => {
                self.name(n) == "annotation-xml"
                    && self.dom.attr(n, "encoding").is_some_and(|e| e.eq_ignore_ascii_case("text/html") || e.eq_ignore_ascii_case("application/xhtml+xml"))
            }
            Ns::Svg => matches!(self.name(n), "foreignObject" | "desc" | "title"),
            Ns::Html => false,
        }
    }

    fn dispatch(&mut self, t: Token) {
        let Some(acn) = self.adjusted_current() else { return self.process(self.mode, t) };
        let html = self.ns[acn as usize] == Ns::Html
            || (self.mathml_text_point(acn) && matches!(&t, Token::Start { name, .. } if name != "mglyph" && name != "malignmark"))
            || (self.mathml_text_point(acn) && matches!(t, Token::Chars(_)))
            || (self.ns[acn as usize] == Ns::Math && self.name(acn) == "annotation-xml" && matches!(&t, Token::Start { name, .. } if name == "svg"))
            || (self.html_point(acn) && matches!(t, Token::Start { .. } | Token::Chars(_)))
            || t == Token::Eof;
        if html {
            self.process(self.mode, t)
        } else {
            self.foreign(t)
        }
    }

    fn foreign(&mut self, t: Token) {
        match t {
            // `run` has made these comments.
            Token::Pi { .. } => {}
            Token::Chars(s) => {
                if s.chars().any(|c| !is_ws(c) && c != '\0') {
                    self.frameset_ok = false;
                }
                self.insert_chars(&s.replace('\0', "\u{fffd}"));
            }
            Token::Comment(c) => self.insert_comment(c, None),
            Token::Doctype { .. } => {}
            Token::Start { name, attrs, self_closing } => {
                let breakout = BREAKOUT.contains(&name.as_str()) || (name == "font" && attrs.iter().any(|(k, _)| matches!(k.as_str(), "color" | "face" | "size")));
                if breakout {
                    while let Some(c) = self.current() {
                        if self.mathml_text_point(c) || self.html_point(c) || self.ns[c as usize] == Ns::Html {
                            break;
                        }
                        self.pop();
                    }
                    return self.process(self.mode, Token::Start { name, attrs, self_closing });
                }
                let ns = self.adjusted_current().map_or(Ns::Html, |n| self.ns[n as usize]);
                let tag = Tag { name, attrs, self_closing };
                self.insert_element(tag, ns);
                if self_closing {
                    self.pop();
                }
            }
            Token::End { name } => {
                if name == "br" || name == "p" {
                    while let Some(c) = self.current() {
                        if self.mathml_text_point(c) || self.html_point(c) || self.ns[c as usize] == Ns::Html {
                            break;
                        }
                        self.pop();
                    }
                    return self.process(self.mode, Token::End { name });
                }
                let Some(mut i) = self.open.len().checked_sub(1) else { return };
                loop {
                    let node = self.open[i];
                    if i == 0 {
                        return;
                    }
                    if self.name(node).eq_ignore_ascii_case(&name) {
                        self.open.truncate(i);
                        return;
                    }
                    i -= 1;
                    if self.ns[self.open[i] as usize] == Ns::Html {
                        return self.process(self.mode, Token::End { name });
                    }
                }
            }
            Token::Eof => {}
        }
    }

    /// Raw text or RCDATA content: the element goes in, the tokenizer switches.
    fn raw_text(&mut self, t: Tag, state: State) {
        self.insert_html(t);
        self.tok.state = state;
        self.orig = self.mode;
        self.mode = Mode::Text;
    }

    fn process(&mut self, mode: Mode, t: Token) {
        use Mode::*;
        match mode {
            Initial => match t {
                Token::Chars(s) => {
                    let (_, rest) = split_ws(&s);
                    if !rest.is_empty() {
                        self.quirks = true;
                        self.mode = BeforeHtml;
                        self.process(BeforeHtml, Token::Chars(rest.to_string()));
                    }
                }
                Token::Comment(c) => self.insert_comment(c, Some((ROOT, None))),
                Token::Doctype { name, public_id, system_id, force_quirks } => {
                    self.quirks = quirky(name.as_deref(), public_id.as_deref(), system_id.as_deref(), force_quirks);
                    if self.opts.keep_all {
                        let id = self.new_node(Data::Doctype { name: name.unwrap_or_default().into(), public_id: public_id.unwrap_or_default(), system_id: system_id.unwrap_or_default() });
                        self.append(ROOT, id);
                    }
                    self.mode = BeforeHtml;
                }
                t => {
                    self.quirks = true;
                    self.mode = BeforeHtml;
                    self.process(BeforeHtml, t);
                }
            },
            BeforeHtml => match t {
                Token::Doctype { .. } => {}
                Token::Comment(c) => self.insert_comment(c, Some((ROOT, None))),
                Token::Chars(s) => {
                    let (_, rest) = split_ws(&s);
                    if !rest.is_empty() {
                        self.before_html_else(Token::Chars(rest.to_string()));
                    }
                }
                Token::Start { name, attrs, self_closing } if name == "html" => {
                    let id = self.create("html", &attrs, Ns::Html);
                    let _ = self_closing;
                    self.append(ROOT, id);
                    self.open.push(id);
                    self.mode = BeforeHead;
                }
                Token::End { ref name } if !matches!(name.as_str(), "head" | "body" | "html" | "br") => {}
                t => self.before_html_else(t),
            },
            BeforeHead => match t {
                Token::Chars(s) => {
                    let (_, rest) = split_ws(&s);
                    if !rest.is_empty() {
                        self.before_head_else(Token::Chars(rest.to_string()));
                    }
                }
                Token::Comment(c) => self.insert_comment(c, None),
                Token::Doctype { .. } => {}
                Token::Start { ref name, .. } if name == "html" => self.process(InBody, t),
                Token::Start { name, attrs, self_closing } if name == "head" => {
                    let id = self.insert_html(Tag { name, attrs, self_closing });
                    self.head = Some(id);
                    self.mode = InHead;
                }
                Token::End { ref name } if !matches!(name.as_str(), "head" | "body" | "html" | "br") => {}
                t => self.before_head_else(t),
            },
            InHead => self.in_head(t),
            InHeadNoscript => match t {
                Token::Doctype { .. } => {}
                Token::Start { ref name, .. } if name == "html" => self.process(InBody, t),
                Token::End { ref name } if name == "noscript" => {
                    self.pop();
                    self.mode = InHead;
                }
                Token::Chars(s) => {
                    let (ws, rest) = split_ws(&s);
                    self.insert_chars(ws);
                    if !rest.is_empty() {
                        self.pop();
                        self.mode = InHead;
                        self.process(InHead, Token::Chars(rest.to_string()));
                    }
                }
                Token::Comment(_) => self.in_head(t),
                Token::Start { ref name, .. } if matches!(name.as_str(), "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style") => self.in_head(t),
                Token::Start { ref name, .. } if name == "head" || name == "noscript" => {}
                Token::End { ref name } if name != "br" => {}
                t => {
                    self.pop();
                    self.mode = InHead;
                    self.process(InHead, t);
                }
            },
            AfterHead => match t {
                Token::Chars(s) => {
                    let (ws, rest) = split_ws(&s);
                    self.insert_chars(ws);
                    if !rest.is_empty() {
                        self.after_head_else(Token::Chars(rest.to_string()));
                    }
                }
                Token::Comment(c) => self.insert_comment(c, None),
                Token::Doctype { .. } => {}
                Token::Start { ref name, .. } if name == "html" => self.process(InBody, t),
                Token::Start { name, attrs, self_closing } if name == "body" => {
                    self.insert_html(Tag { name, attrs, self_closing });
                    self.frameset_ok = false;
                    self.mode = InBody;
                }
                Token::Start { name, attrs, self_closing } if name == "frameset" => {
                    self.insert_html(Tag { name, attrs, self_closing });
                    self.mode = InFrameset;
                }
                Token::Start { ref name, .. }
                    if matches!(name.as_str(), "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style" | "template" | "title") =>
                {
                    let Some(head) = self.head else { return };
                    self.open.push(head);
                    self.in_head(t);
                    self.remove_from_stack(head);
                }
                Token::End { ref name } if name == "template" => self.in_head(t),
                Token::Start { ref name, .. } if name == "head" => {}
                Token::End { ref name } if !matches!(name.as_str(), "body" | "html" | "br") => {}
                t => self.after_head_else(t),
            },
            InBody => self.in_body(t),
            Text => match t {
                Token::Chars(s) => self.insert_chars(&s),
                Token::Eof => {
                    self.pop();
                    self.mode = self.orig;
                    self.process(self.orig, Token::Eof);
                }
                _ => {
                    self.pop();
                    self.mode = self.orig;
                }
            },
            InTable => self.in_table(t),
            InTableText => match t {
                Token::Chars(s) => self.table_text.push_str(&s.replace('\0', "")),
                t => {
                    let pending = std::mem::take(&mut self.table_text);
                    if pending.chars().any(|c| !is_ws(c)) {
                        self.foster = true;
                        self.in_body(Token::Chars(pending));
                        self.foster = false;
                    } else {
                        self.insert_chars(&pending);
                    }
                    self.mode = self.orig;
                    self.process(self.mode, t);
                }
            },
            InCaption => match t {
                Token::End { ref name } if name == "caption" => {
                    self.close_caption();
                }
                Token::Start { ref name, .. } if matches!(name.as_str(), "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr") => {
                    if self.close_caption() {
                        self.process(self.mode, t);
                    }
                }
                Token::End { ref name } if name == "table" => {
                    if self.close_caption() {
                        self.process(self.mode, t);
                    }
                }
                Token::End { ref name } if matches!(name.as_str(), "body" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr") => {}
                t => self.in_body(t),
            },
            InColumnGroup => match t {
                Token::Chars(s) => {
                    let (ws, rest) = split_ws(&s);
                    self.insert_chars(ws);
                    if !rest.is_empty() {
                        self.colgroup_else(Token::Chars(rest.to_string()));
                    }
                }
                Token::Comment(c) => self.insert_comment(c, None),
                Token::Doctype { .. } => {}
                Token::Start { ref name, .. } if name == "html" => self.in_body(t),
                Token::Start { name, attrs, self_closing } if name == "col" => {
                    self.insert_html(Tag { name, attrs, self_closing });
                    self.pop();
                }
                Token::End { ref name } if name == "colgroup" => {
                    if self.current_is("colgroup") {
                        self.pop();
                        self.mode = InTable;
                    }
                }
                Token::End { ref name } if name == "col" => {}
                Token::Start { ref name, .. } | Token::End { ref name } if name == "template" => self.in_head(t),
                Token::Eof => self.in_body(t),
                t => self.colgroup_else(t),
            },
            InTableBody => match t {
                Token::Start { name, attrs, self_closing } if name == "tr" => {
                    self.clear_to(&["tbody", "tfoot", "thead", "template", "html"]);
                    self.insert_html(Tag { name, attrs, self_closing });
                    self.mode = InRow;
                }
                Token::Start { ref name, .. } if name == "th" || name == "td" => {
                    self.clear_to(&["tbody", "tfoot", "thead", "template", "html"]);
                    self.insert_named("tr");
                    self.mode = InRow;
                    self.process(InRow, t);
                }
                Token::End { ref name } if matches!(name.as_str(), "tbody" | "tfoot" | "thead") => {
                    if self.in_scope(name, Scope::Table) {
                        self.clear_to(&["tbody", "tfoot", "thead", "template", "html"]);
                        self.pop();
                        self.mode = InTable;
                    }
                }
                Token::Start { ref name, .. } if matches!(name.as_str(), "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead") => self.table_body_out(t),
                Token::End { ref name } if name == "table" => self.table_body_out(t),
                Token::End { ref name } if matches!(name.as_str(), "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr") => {}
                t => self.in_table(t),
            },
            InRow => match t {
                Token::Start { name, attrs, self_closing } if name == "th" || name == "td" => {
                    self.clear_to(&["tr", "template", "html"]);
                    self.insert_html(Tag { name, attrs, self_closing });
                    self.mode = InCell;
                    self.fmt.push(Fmt::Marker);
                }
                Token::End { ref name } if name == "tr" => {
                    self.close_row();
                }
                Token::Start { ref name, .. } if matches!(name.as_str(), "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr") => {
                    if self.close_row() {
                        self.process(self.mode, t);
                    }
                }
                Token::End { ref name } if name == "table" => {
                    if self.close_row() {
                        self.process(self.mode, t);
                    }
                }
                Token::End { ref name } if matches!(name.as_str(), "tbody" | "tfoot" | "thead") => {
                    if self.in_scope(name, Scope::Table) && self.close_row() {
                        self.process(self.mode, t);
                    }
                }
                Token::End { ref name } if matches!(name.as_str(), "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th") => {}
                t => self.in_table(t),
            },
            InCell => match t {
                Token::End { ref name } if name == "td" || name == "th" => {
                    if self.in_scope(name, Scope::Table) {
                        self.generate_implied_end(None);
                        self.pop_until(&[name.as_str()]);
                        self.clear_fmt_to_marker();
                        self.mode = InRow;
                    }
                }
                Token::Start { ref name, .. } if matches!(name.as_str(), "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr") => {
                    if self.in_scope("td", Scope::Table) || self.in_scope("th", Scope::Table) {
                        self.close_cell();
                        self.process(self.mode, t);
                    }
                }
                Token::End { ref name } if matches!(name.as_str(), "body" | "caption" | "col" | "colgroup" | "html") => {}
                Token::End { ref name } if matches!(name.as_str(), "table" | "tbody" | "tfoot" | "thead" | "tr") => {
                    if self.in_scope(name, Scope::Table) {
                        self.close_cell();
                        self.process(self.mode, t);
                    }
                }
                t => self.in_body(t),
            },
            InTemplate => match t {
                Token::Chars(_) | Token::Comment(_) | Token::Pi { .. } | Token::Doctype { .. } => self.in_body(t),
                Token::Start { ref name, .. }
                    if matches!(name.as_str(), "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style" | "template" | "title") =>
                {
                    self.in_head(t)
                }
                Token::End { ref name } if name == "template" => self.in_head(t),
                Token::Start { ref name, .. } => {
                    let m = match name.as_str() {
                        "caption" | "colgroup" | "tbody" | "tfoot" | "thead" => InTable,
                        "col" => InColumnGroup,
                        "tr" => InTableBody,
                        "td" | "th" => InRow,
                        _ => InBody,
                    };
                    self.templates.pop();
                    self.templates.push(m);
                    self.mode = m;
                    self.process(m, t);
                }
                Token::End { .. } => {}
                Token::Eof => {
                    if !self.template_open() {
                        self.stop();
                        return;
                    }
                    self.pop_until(&["template"]);
                    self.clear_fmt_to_marker();
                    self.templates.pop();
                    self.reset_mode();
                    self.process(self.mode, Token::Eof);
                }
            },
            AfterBody => match t {
                Token::Chars(ref s) if s.chars().all(is_ws) => self.in_body(t),
                Token::Chars(s) => {
                    let (ws, rest) = split_ws(&s);
                    self.in_body(Token::Chars(ws.to_string()));
                    self.mode = InBody;
                    self.process(InBody, Token::Chars(rest.to_string()));
                }
                Token::Comment(c) => {
                    let html = self.open.first().copied().unwrap_or(ROOT);
                    self.insert_comment(c, Some((html, None)));
                }
                Token::Doctype { .. } => {}
                Token::Start { ref name, .. } if name == "html" => self.in_body(t),
                Token::End { ref name } if name == "html" => {
                    if self.context.is_none() {
                        self.mode = AfterAfterBody;
                    }
                }
                Token::Eof => self.stop(),
                t => {
                    self.mode = InBody;
                    self.process(InBody, t);
                }
            },
            InFrameset | AfterFrameset => {
                let after = mode == AfterFrameset;
                match t {
                    Token::Chars(s) => {
                        let ws: String = s.chars().filter(|&c| is_ws(c)).collect();
                        self.insert_chars(&ws);
                    }
                    Token::Comment(c) => self.insert_comment(c, None),
                    Token::Doctype { .. } => {}
                    Token::Start { ref name, .. } if name == "html" => self.in_body(t),
                    Token::Start { name, attrs, self_closing } if name == "frameset" && !after => {
                        self.insert_html(Tag { name, attrs, self_closing });
                    }
                    Token::End { ref name } if name == "frameset" && !after => {
                        if self.open.len() > 1 {
                            self.pop();
                            if self.context.is_none() && !self.current_is("frameset") {
                                self.mode = AfterFrameset;
                            }
                        }
                    }
                    Token::Start { name, attrs, self_closing } if name == "frame" && !after => {
                        self.insert_html(Tag { name, attrs, self_closing });
                        self.pop();
                    }
                    Token::End { ref name } if name == "html" && after => self.mode = AfterAfterFrameset,
                    Token::Start { ref name, .. } if name == "noframes" => self.in_head(t),
                    Token::Eof => self.stop(),
                    _ => {}
                }
            }
            AfterAfterBody | AfterAfterFrameset => match t {
                Token::Comment(c) => self.insert_comment(c, Some((ROOT, None))),
                Token::Doctype { .. } => self.in_body(t),
                Token::Chars(ref s) if s.chars().all(is_ws) => self.in_body(t),
                Token::Start { ref name, .. } if name == "html" => self.in_body(t),
                Token::Eof => self.stop(),
                Token::Start { ref name, .. } if name == "noframes" && mode == AfterAfterFrameset => self.in_head(t),
                Token::Chars(s) if mode == AfterAfterBody => {
                    let (ws, rest) = split_ws(&s);
                    self.in_body(Token::Chars(ws.to_string()));
                    self.mode = InBody;
                    self.process(InBody, Token::Chars(rest.to_string()));
                }
                t if mode == AfterAfterBody => {
                    self.mode = InBody;
                    self.process(InBody, t);
                }
                Token::Chars(s) => {
                    let ws: String = s.chars().filter(|&c| is_ws(c)).collect();
                    self.in_body(Token::Chars(ws));
                }
                _ => {}
            },
        }
    }

    fn before_html_else(&mut self, t: Token) {
        let id = self.create("html", &[], Ns::Html);
        self.append(ROOT, id);
        self.open.push(id);
        self.mode = Mode::BeforeHead;
        self.process(Mode::BeforeHead, t);
    }

    fn before_head_else(&mut self, t: Token) {
        let id = self.insert_named("head");
        self.head = Some(id);
        self.mode = Mode::InHead;
        self.process(Mode::InHead, t);
    }

    fn after_head_else(&mut self, t: Token) {
        self.insert_named("body");
        self.mode = Mode::InBody;
        self.process(Mode::InBody, t);
    }

    fn colgroup_else(&mut self, t: Token) {
        if self.current_is("colgroup") {
            self.pop();
            self.mode = Mode::InTable;
            self.process(Mode::InTable, t);
        }
    }

    fn table_body_out(&mut self, t: Token) {
        if !(self.in_scope("tbody", Scope::Table) || self.in_scope("thead", Scope::Table) || self.in_scope("tfoot", Scope::Table)) {
            return;
        }
        self.clear_to(&["tbody", "tfoot", "thead", "template", "html"]);
        self.pop();
        self.mode = Mode::InTable;
        self.process(Mode::InTable, t);
    }

    fn close_caption(&mut self) -> bool {
        if !self.in_scope("caption", Scope::Table) {
            return false;
        }
        self.generate_implied_end(None);
        self.pop_until(&["caption"]);
        self.clear_fmt_to_marker();
        self.mode = Mode::InTable;
        true
    }

    fn close_row(&mut self) -> bool {
        if !self.in_scope("tr", Scope::Table) {
            return false;
        }
        self.clear_to(&["tr", "template", "html"]);
        self.pop();
        self.mode = Mode::InTableBody;
        true
    }

    fn close_cell(&mut self) {
        self.generate_implied_end(None);
        self.pop_until(&["td", "th"]);
        self.clear_fmt_to_marker();
        self.mode = Mode::InRow;
    }

    /// Pops until the current node is one of `names` (clearing back to a table context).
    fn clear_to(&mut self, names: &[&str]) {
        while let Some(c) = self.current() {
            if self.is_one_of(c, names) {
                break;
            }
            self.pop();
        }
    }

    fn stop(&mut self) {
        self.open.clear();
        self.stopped = true;
    }

    fn in_head(&mut self, t: Token) {
        match t {
            Token::Chars(s) => {
                let (ws, rest) = split_ws(&s);
                self.insert_chars(ws);
                if !rest.is_empty() {
                    self.head_else(Token::Chars(rest.to_string()));
                }
            }
            Token::Comment(c) => self.insert_comment(c, None),
            Token::Doctype { .. } => {}
            Token::Start { ref name, .. } if name == "html" => self.in_body(t),
            Token::Start { name, attrs, self_closing } if matches!(name.as_str(), "base" | "basefont" | "bgsound" | "link" | "meta") => {
                self.insert_html(Tag { name, attrs, self_closing });
                self.pop();
            }
            Token::Start { name, attrs, self_closing } if name == "title" => self.raw_text(Tag { name, attrs, self_closing }, State::Rcdata),
            Token::Start { name, attrs, self_closing } if name == "noframes" || name == "style" || (name == "noscript" && self.opts.scripting) => {
                self.raw_text(Tag { name, attrs, self_closing }, State::Rawtext)
            }
            Token::Start { name, attrs, self_closing } if name == "noscript" => {
                self.insert_html(Tag { name, attrs, self_closing });
                self.mode = Mode::InHeadNoscript;
            }
            Token::Start { name, attrs, self_closing } if name == "script" => self.raw_text(Tag { name, attrs, self_closing }, State::ScriptData),
            Token::End { ref name } if name == "head" => {
                self.pop();
                self.mode = Mode::AfterHead;
            }
            Token::Start { name, attrs, self_closing } if name == "template" => {
                self.insert_html(Tag { name, attrs, self_closing });
                self.fmt.push(Fmt::Marker);
                self.frameset_ok = false;
                self.mode = Mode::InTemplate;
                self.templates.push(Mode::InTemplate);
            }
            Token::End { ref name } if name == "template" => {
                if !self.template_open() {
                    return;
                }
                self.generate_all_implied_end();
                self.pop_until(&["template"]);
                self.clear_fmt_to_marker();
                self.templates.pop();
                self.reset_mode();
            }
            Token::Start { ref name, .. } if name == "head" => {}
            Token::End { ref name } if !matches!(name.as_str(), "body" | "html" | "br") => {}
            t => self.head_else(t),
        }
    }

    fn head_else(&mut self, t: Token) {
        self.pop();
        self.mode = Mode::AfterHead;
        self.process(Mode::AfterHead, t);
    }

    fn in_table(&mut self, t: Token) {
        match t {
            Token::Chars(_) if self.current().is_some_and(|c| self.is_one_of(c, &["table", "tbody", "template", "tfoot", "thead", "tr"])) => {
                self.table_text.clear();
                self.orig = self.mode;
                self.mode = Mode::InTableText;
                self.process(Mode::InTableText, t);
            }
            Token::Comment(c) => self.insert_comment(c, None),
            Token::Doctype { .. } => {}
            Token::Start { name, attrs, self_closing } if name == "caption" => {
                self.clear_to(&["table", "template", "html"]);
                self.fmt.push(Fmt::Marker);
                self.insert_html(Tag { name, attrs, self_closing });
                self.mode = Mode::InCaption;
            }
            Token::Start { name, attrs, self_closing } if name == "colgroup" => {
                self.clear_to(&["table", "template", "html"]);
                self.insert_html(Tag { name, attrs, self_closing });
                self.mode = Mode::InColumnGroup;
            }
            Token::Start { ref name, .. } if name == "col" => {
                self.clear_to(&["table", "template", "html"]);
                self.insert_named("colgroup");
                self.mode = Mode::InColumnGroup;
                self.process(Mode::InColumnGroup, t);
            }
            Token::Start { name, attrs, self_closing } if matches!(name.as_str(), "tbody" | "tfoot" | "thead") => {
                self.clear_to(&["table", "template", "html"]);
                self.insert_html(Tag { name, attrs, self_closing });
                self.mode = Mode::InTableBody;
            }
            Token::Start { ref name, .. } if matches!(name.as_str(), "td" | "th" | "tr") => {
                self.clear_to(&["table", "template", "html"]);
                self.insert_named("tbody");
                self.mode = Mode::InTableBody;
                self.process(Mode::InTableBody, t);
            }
            Token::Start { ref name, .. } if name == "table" => {
                if self.in_scope("table", Scope::Table) {
                    self.pop_until(&["table"]);
                    self.reset_mode();
                    self.process(self.mode, t);
                }
            }
            Token::End { ref name } if name == "table" => {
                if self.in_scope("table", Scope::Table) {
                    self.pop_until(&["table"]);
                    self.reset_mode();
                }
            }
            Token::End { ref name } if matches!(name.as_str(), "body" | "caption" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr") => {}
            Token::Start { ref name, .. } if matches!(name.as_str(), "style" | "script" | "template") => self.in_head(t),
            Token::End { ref name } if name == "template" => self.in_head(t),
            Token::Start { ref name, ref attrs, .. } if name == "input" && attrs.iter().any(|(k, v)| k == "type" && v.eq_ignore_ascii_case("hidden")) => {
                let Token::Start { name, attrs, self_closing } = t else { unreachable!() };
                self.insert_html(Tag { name, attrs, self_closing });
                self.pop();
            }
            Token::Start { name, attrs, self_closing } if name == "form" => {
                if self.form.is_some() && !self.template_open() {
                    return;
                }
                let id = self.insert_html(Tag { name, attrs, self_closing });
                if !self.template_open() {
                    self.form = Some(id);
                }
                self.pop();
            }
            Token::Eof => self.in_body(t),
            t => {
                self.foster = true;
                self.in_body(t);
                self.foster = false;
            }
        }
    }

    fn in_body(&mut self, t: Token) {
        match t {
            Token::Pi { .. } => {}
            Token::Chars(s) => {
                let s = if s.contains('\0') { s.replace('\0', "") } else { s };
                if s.is_empty() {
                    return;
                }
                self.reconstruct_fmt();
                if s.bytes().any(|c| !matches!(c, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')) {
                    self.frameset_ok = false;
                }
                self.insert_text(std::borrow::Cow::Owned(s));
            }
            Token::Comment(c) => self.insert_comment(c, None),
            Token::Doctype { .. } => {}
            Token::Start { name, attrs, self_closing } => self.body_start(Tag { name, attrs, self_closing }),
            Token::End { name } => self.body_end(&name),
            Token::Eof => {
                if !self.templates.is_empty() {
                    self.process(Mode::InTemplate, Token::Eof);
                } else {
                    self.stop();
                }
            }
        }
    }

    fn body_start(&mut self, t: Tag) {
        let n = t.name.as_str();
        match n {
            "html" => {
                if self.template_open() {
                    return;
                }
                if let Some(&root) = self.open.first() {
                    self.add_missing_attrs(root, &t);
                }
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style" | "template" | "title" => {
                self.in_head(Token::Start { name: t.name, attrs: t.attrs, self_closing: t.self_closing })
            }
            "body" => {
                if self.open.len() < 2 || !self.is(self.open[1], "body") || self.template_open() {
                    return;
                }
                self.frameset_ok = false;
                let body = self.open[1];
                self.add_missing_attrs(body, &t);
            }
            "frameset" => {
                if self.open.len() < 2 || !self.is(self.open[1], "body") || !self.frameset_ok {
                    return;
                }
                let body = self.open[1];
                self.detach(body);
                self.open.truncate(1);
                self.insert_html(t);
                self.mode = Mode::InFrameset;
            }
            "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dialog" | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure"
            | "footer" | "header" | "hgroup" | "main" | "menu" | "nav" | "ol" | "p" | "search" | "section" | "summary" | "ul" => {
                self.close_p();
                self.insert_html(t);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_p();
                if self.current().is_some_and(|c| self.is_one_of(c, HEADINGS)) {
                    self.pop();
                }
                self.insert_html(t);
            }
            "pre" | "listing" => {
                self.close_p();
                self.insert_html(t);
                self.skip_lf = true;
                self.frameset_ok = false;
            }
            "form" => {
                if self.form.is_some() && !self.template_open() {
                    return;
                }
                self.close_p();
                let id = self.insert_html(t);
                if !self.template_open() {
                    self.form = Some(id);
                }
            }
            "li" | "dd" | "dt" => {
                self.frameset_ok = false;
                let names: &[&str] = if n == "li" { &["li"] } else { &["dd", "dt"] };
                for i in (0..self.open.len()).rev() {
                    let node = self.open[i];
                    if self.is_one_of(node, names) {
                        let nm = self.name(node).to_string();
                        self.generate_implied_end(Some(&nm));
                        self.pop_until(&[nm.as_str()]);
                        break;
                    }
                    if self.special(node) && !self.is_one_of(node, &["address", "div", "p"]) {
                        break;
                    }
                }
                self.close_p();
                self.insert_html(t);
            }
            "plaintext" => {
                self.close_p();
                self.insert_html(t);
                self.tok.state = State::Plaintext;
            }
            "button" => {
                if self.in_scope("button", Scope::Default) {
                    self.generate_implied_end(None);
                    self.pop_until(&["button"]);
                }
                self.reconstruct_fmt();
                self.insert_html(t);
                self.frameset_ok = false;
            }
            "a" => {
                let mut found = None;
                for f in self.fmt.iter().rev() {
                    match f {
                        Fmt::Marker => break,
                        Fmt::El(id, _) if self.is(*id, "a") => {
                            found = Some(*id);
                            break;
                        }
                        _ => {}
                    }
                }
                if let Some(a) = found {
                    self.adoption("a");
                    if let Some(i) = self.fmt_index(a) {
                        self.fmt.remove(i);
                    }
                    self.remove_from_stack(a);
                }
                self.reconstruct_fmt();
                let id = self.insert_html(t.clone());
                self.push_fmt(id, t);
            }
            "b" | "big" | "code" | "em" | "font" | "i" | "s" | "small" | "strike" | "strong" | "tt" | "u" => {
                self.reconstruct_fmt();
                let id = self.insert_html(t.clone());
                self.push_fmt(id, t);
            }
            "nobr" => {
                self.reconstruct_fmt();
                if self.in_scope("nobr", Scope::Default) {
                    if !self.adoption("nobr") {
                        self.any_other_end("nobr");
                    }
                    self.reconstruct_fmt();
                }
                let id = self.insert_html(t.clone());
                self.push_fmt(id, t);
            }
            "applet" | "marquee" | "object" => {
                self.reconstruct_fmt();
                self.insert_html(t);
                self.fmt.push(Fmt::Marker);
                self.frameset_ok = false;
            }
            "table" => {
                if !self.quirks {
                    self.close_p();
                }
                self.insert_html(t);
                self.frameset_ok = false;
                self.mode = Mode::InTable;
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" => {
                self.reconstruct_fmt();
                self.insert_html(t);
                self.pop();
                self.frameset_ok = false;
            }
            "input" => {
                if self.context_is("select") {
                    return;
                }
                if self.in_scope("select", Scope::Default) {
                    self.pop_until(&["select"]);
                }
                self.reconstruct_fmt();
                if !attr(&t, "type").is_some_and(|v| v.eq_ignore_ascii_case("hidden")) {
                    self.frameset_ok = false;
                }
                self.insert_html(t);
                self.pop();
            }
            "param" | "source" | "track" => {
                self.insert_html(t);
                self.pop();
            }
            "hr" => {
                self.close_p();
                if self.in_scope("select", Scope::Default) {
                    self.generate_implied_end(None);
                }
                self.insert_html(t);
                self.pop();
                self.frameset_ok = false;
            }
            "image" => self.body_start(Tag { name: "img".into(), ..t }),
            "textarea" => {
                self.insert_html(t);
                self.skip_lf = true;
                self.tok.state = State::Rcdata;
                self.orig = self.mode;
                self.frameset_ok = false;
                self.mode = Mode::Text;
            }
            "xmp" => {
                self.close_p();
                self.reconstruct_fmt();
                self.frameset_ok = false;
                self.raw_text(t, State::Rawtext);
            }
            "iframe" => {
                self.frameset_ok = false;
                self.raw_text(t, State::Rawtext);
            }
            "noembed" => self.raw_text(t, State::Rawtext),
            "noscript" if self.opts.scripting => self.raw_text(t, State::Rawtext),
            "select" => {
                if self.context_is("select") {
                    return;
                }
                if self.in_scope("select", Scope::Default) {
                    self.pop_until(&["select"]);
                    return;
                }
                self.reconstruct_fmt();
                self.insert_html(t);
                self.frameset_ok = false;
            }
            "optgroup" | "option" => {
                if self.in_scope("select", Scope::Default) {
                    self.generate_implied_end(if n == "option" { Some("optgroup") } else { None });
                } else if self.current_is("option") {
                    self.pop();
                }
                self.reconstruct_fmt();
                self.insert_html(t);
            }
            "rb" | "rtc" => {
                if self.in_scope("ruby", Scope::Default) {
                    self.generate_implied_end(None);
                }
                self.insert_html(t);
            }
            "rp" | "rt" => {
                if self.in_scope("ruby", Scope::Default) {
                    self.generate_implied_end(Some("rtc"));
                }
                self.insert_html(t);
            }
            "math" | "svg" => {
                self.reconstruct_fmt();
                let ns = if n == "math" { Ns::Math } else { Ns::Svg };
                let self_closing = t.self_closing;
                self.insert_element(t, ns);
                if self_closing {
                    self.pop();
                }
            }
            "caption" | "col" | "colgroup" | "frame" | "head" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" => {}
            _ => {
                self.reconstruct_fmt();
                self.insert_html(t);
            }
        }
    }

    fn add_missing_attrs(&mut self, id: NodeId, t: &Tag) {
        if let Data::Element { attrs, .. } = &mut self.dom.nodes[id as usize].data {
            for (k, v) in &t.attrs {
                if !attrs.iter().any(|(a, _)| **a == **k) {
                    attrs.push((k.as_str().into(), v.clone()));
                }
            }
        }
    }

    fn body_end(&mut self, n: &str) {
        match n {
            "template" => self.in_head(Token::End { name: n.into() }),
            "body" => {
                if self.in_scope("body", Scope::Default) {
                    self.mode = Mode::AfterBody;
                }
            }
            "html" => {
                if self.in_scope("body", Scope::Default) {
                    self.mode = Mode::AfterBody;
                    self.process(Mode::AfterBody, Token::End { name: n.into() });
                }
            }
            "address" | "article" | "aside" | "blockquote" | "button" | "center" | "details" | "dialog" | "dir" | "div" | "dl" | "fieldset" | "figcaption"
            | "figure" | "footer" | "header" | "hgroup" | "listing" | "main" | "menu" | "nav" | "ol" | "pre" | "search" | "section" | "select" | "summary" | "ul" => {
                if self.in_scope(n, Scope::Default) {
                    self.generate_implied_end(None);
                    self.pop_until(&[n]);
                }
            }
            "form" => {
                if !self.template_open() {
                    let node = self.form.take();
                    let Some(node) = node else { return };
                    if !self.in_scope_by(|x| x == node, Scope::Default) {
                        return;
                    }
                    self.generate_implied_end(None);
                    self.remove_from_stack(node);
                } else {
                    if !self.in_scope("form", Scope::Default) {
                        return;
                    }
                    self.generate_implied_end(None);
                    self.pop_until(&["form"]);
                }
            }
            "p" => {
                if !self.in_scope("p", Scope::Button) {
                    self.insert_named("p");
                }
                self.close_p();
            }
            "li" => {
                if self.in_scope("li", Scope::ListItem) {
                    self.generate_implied_end(Some("li"));
                    self.pop_until(&["li"]);
                }
            }
            "dd" | "dt" => {
                if self.in_scope(n, Scope::Default) {
                    self.generate_implied_end(Some(n));
                    self.pop_until(&[n]);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if self.in_scope_by(|x| self.is_one_of(x, HEADINGS), Scope::Default) {
                    self.generate_implied_end(None);
                    self.pop_until(HEADINGS);
                }
            }
            "a" | "b" | "big" | "code" | "em" | "font" | "i" | "nobr" | "s" | "small" | "strike" | "strong" | "tt" | "u" => {
                if !self.adoption(n) {
                    self.any_other_end(n);
                }
            }
            "applet" | "marquee" | "object" => {
                if self.in_scope(n, Scope::Default) {
                    self.generate_implied_end(None);
                    self.pop_until(&[n]);
                    self.clear_fmt_to_marker();
                }
            }
            "br" => self.body_start(Tag { name: "br".into(), attrs: Vec::new(), self_closing: false }),
            _ => self.any_other_end(n),
        }
    }

    fn any_other_end(&mut self, n: &str) {
        for i in (0..self.open.len()).rev() {
            let node = self.open[i];
            if self.is(node, n) {
                self.generate_implied_end(Some(n));
                self.open.truncate(i);
                return;
            }
            if self.special(node) {
                return;
            }
        }
    }

    // ------------------------------------------------------------ the end

    /// The document, renumbered into document order (what isn't in the tree
    /// goes); for a fragment, the root element's children become the document's.
    /// A deep copy of `id`, not yet in the tree.
    fn clone_tree(&mut self, id: NodeId) -> NodeId {
        let copy = self.new_node(self.dom.nodes[id as usize].data.clone());
        self.ns[copy as usize] = self.ns[id as usize];
        if let Some(v) = self.dom.ns.get(&id).cloned() {
            self.dom.ns.insert(copy, v);
        }
        if let Some(v) = self.dom.attr_ns.get(&id).cloned() {
            self.dom.attr_ns.insert(copy, v);
        }
        for c in self.dom.nodes[id as usize].children.clone() {
            let k = self.clone_tree(c);
            self.append(copy, k);
        }
        copy
    }

    /// Copies each select's selected option into its first `<selectedcontent>`,
    /// as a select's "children parsed" steps do once the parser is done with it.
    fn fill_selectedcontent(&mut self) {
        let selects: Vec<NodeId> = (0..self.dom.nodes.len() as NodeId).filter(|&n| self.is(n, "select") && self.dom.attr(n, "multiple").is_none()).collect();
        for select in selects {
            let (mut options, mut target) = (Vec::new(), None);
            let mut stack: Vec<NodeId> = self.dom.nodes[select as usize].children.iter().rev().copied().collect();
            while let Some(n) = stack.pop() {
                if self.is_one_of(n, &["select", "datalist"]) {
                    continue;
                }
                if self.is(n, "option") {
                    options.push(n);
                } else if self.is(n, "selectedcontent") && target.is_none() {
                    target = Some(n);
                }
                stack.extend(self.dom.nodes[n as usize].children.iter().rev());
            }
            let Some(target) = target else { continue };
            let chosen = options.iter().rev().find(|&&o| self.dom.attr(o, "selected").is_some()).or_else(|| options.iter().find(|&&o| self.dom.attr(o, "disabled").is_none()));
            let Some(&option) = chosen else { continue };
            for c in std::mem::take(&mut self.dom.nodes[target as usize].children) {
                self.dom.nodes[c as usize].parent = c;
            }
            for c in self.dom.nodes[option as usize].children.clone() {
                let k = self.clone_tree(c);
                self.append(target, k);
            }
        }
    }

    /// Moves each template's children into its contents fragment.
    fn split_templates(&mut self) {
        let templates: Vec<NodeId> = (0..self.dom.nodes.len() as NodeId).filter(|&n| self.is(n, "template")).collect();
        for t in templates {
            let f = self.new_node(Data::Element { name: FRAGMENT.into(), attrs: Vec::new() });
            let kids = std::mem::take(&mut self.dom.nodes[t as usize].children);
            for &k in &kids {
                self.dom.nodes[k as usize].parent = f;
            }
            self.dom.nodes[f as usize].children = kids;
            self.dom.contents.insert(t, f);
        }
    }

    fn finish(mut self, fragment: bool) -> Dom {
        self.split_templates();
        if self.dom.nodes.iter().any(|n| matches!(&n.data, Data::Element { name, .. } if &**name == "selectedcontent")) {
            self.fill_selectedcontent();
        }
        if fragment {
            let root = self.dom.nodes[ROOT as usize].children.first().copied();
            if let Some(r) = root {
                let kids = std::mem::take(&mut self.dom.nodes[r as usize].children);
                for &k in &kids {
                    self.dom.nodes[k as usize].parent = ROOT;
                }
                self.dom.nodes[ROOT as usize].children = kids;
            }
        }
        renumber(self.dom)
    }
}

/// The same tree with its nodes in document order (pre-order), dropping nodes outside it.
fn renumber(mut dom: Dom) -> Dom {
    let n = dom.nodes.len();
    let mut order: Vec<NodeId> = Vec::with_capacity(n);
    let mut stack = vec![ROOT];
    while let Some(id) = stack.pop() {
        order.push(id);
        for &c in dom.nodes[id as usize].children.iter().rev() {
            stack.push(c);
        }
        if let Some(&f) = dom.contents.get(&id) {
            stack.push(f);
        }
    }
    let in_order = order.iter().enumerate().all(|(i, &id)| i as NodeId == id);
    if in_order && order.len() == n {
        return dom;
    }
    let mut map = vec![u32::MAX; n];
    for (i, &id) in order.iter().enumerate() {
        map[id as usize] = i as NodeId;
    }
    let mut old: Vec<Option<Node>> = std::mem::take(&mut dom.nodes).into_iter().map(Some).collect();
    let mut nodes = Vec::with_capacity(order.len());
    for &id in &order {
        let mut node = old[id as usize].take().expect("each node once");
        node.parent = if id == ROOT { ROOT } else { map[node.parent as usize] };
        for c in &mut node.children {
            *c = map[*c as usize];
        }
        nodes.push(node);
    }
    let ns = dom.ns.drain().filter(|(k, _)| map[*k as usize] != u32::MAX).map(|(k, v)| (map[k as usize], v)).collect();
    let attr_ns = dom.attr_ns.drain().filter(|(k, _)| map[*k as usize] != u32::MAX).map(|(k, v)| (map[k as usize], v)).collect();
    let contents = dom.contents.drain().filter(|(k, _)| map[*k as usize] != u32::MAX).map(|(k, v)| (map[k as usize], map[v as usize])).collect();
    Dom { nodes, ns, attr_ns, contents, log: None, live: Default::default(), shadow: Default::default(), scroll: Default::default(), version: (0, 0) }
}

/// Whether a doctype puts the document in quirks mode (13.2.6.4.1; limited quirks isn't kept apart).
fn quirky(name: Option<&str>, public: Option<&str>, system: Option<&str>, force: bool) -> bool {
    const PREFIXES: &[&str] = &[
        "+//silmaril//dtd html pro v0r11 19970101//", "-//as//dtd html 3.0 aswedit + extensions//", "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
        "-//ietf//dtd html 2.0 level 1//", "-//ietf//dtd html 2.0 level 2//", "-//ietf//dtd html 2.0 strict level 1//", "-//ietf//dtd html 2.0 strict level 2//",
        "-//ietf//dtd html 2.0 strict//", "-//ietf//dtd html 2.0//", "-//ietf//dtd html 2.1e//", "-//ietf//dtd html 3.0//", "-//ietf//dtd html 3.2 final//",
        "-//ietf//dtd html 3.2//", "-//ietf//dtd html 3//", "-//ietf//dtd html level 0//", "-//ietf//dtd html level 1//", "-//ietf//dtd html level 2//",
        "-//ietf//dtd html level 3//", "-//ietf//dtd html strict level 0//", "-//ietf//dtd html strict level 1//", "-//ietf//dtd html strict level 2//",
        "-//ietf//dtd html strict level 3//", "-//ietf//dtd html strict//", "-//ietf//dtd html//", "-//metrius//dtd metrius presentational//",
        "-//microsoft//dtd internet explorer 2.0 html strict//", "-//microsoft//dtd internet explorer 2.0 html//", "-//microsoft//dtd internet explorer 2.0 tables//",
        "-//microsoft//dtd internet explorer 3.0 html strict//", "-//microsoft//dtd internet explorer 3.0 html//", "-//microsoft//dtd internet explorer 3.0 tables//",
        "-//netscape comm. corp.//dtd html//", "-//netscape comm. corp.//dtd strict html//", "-//o'reilly and associates//dtd html 2.0//",
        "-//o'reilly and associates//dtd html extended 1.0//", "-//o'reilly and associates//dtd html extended relaxed 1.0//",
        "-//sq//dtd html 2.0 hotmetal + extensions//", "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
        "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//", "-//spyglass//dtd html 2.0 extended//", "-//sun microsystems corp.//dtd hotjava html//",
        "-//sun microsystems corp.//dtd hotjava strict html//", "-//w3c//dtd html 3 1995-03-24//", "-//w3c//dtd html 3.2 draft//", "-//w3c//dtd html 3.2 final//",
        "-//w3c//dtd html 3.2//", "-//w3c//dtd html 3.2s draft//", "-//w3c//dtd html 4.0 frameset//", "-//w3c//dtd html 4.0 transitional//",
        "-//w3c//dtd html experimental 19960712//", "-//w3c//dtd html experimental 970421//", "-//w3c//dtd w3 html//", "-//w3o//dtd w3 html 3.0//",
        "-//webtechs//dtd mozilla html 2.0//", "-//webtechs//dtd mozilla html//",
    ];
    if force || name != Some("html") {
        return true;
    }
    let p = public.map(|p| p.to_ascii_lowercase());
    if let Some(p) = &p {
        if p == "-//w3o//dtd w3 html strict 3.0//en//" || p == "-/w3c/dtd html 4.0 transitional/en" || p == "html" || PREFIXES.iter().any(|x| p.starts_with(x)) {
            return true;
        }
        if system.is_none() && (p.starts_with("-//w3c//dtd html 4.01 frameset//") || p.starts_with("-//w3c//dtd html 4.01 transitional//")) {
            return true;
        }
    }
    system.is_some_and(|s| s.eq_ignore_ascii_case("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd"))
}

/// A tree in the html5lib tests' format (`| <html>` lines), for checking the parser.
pub fn tree_dump(dom: &Dom) -> String {
    fn walk(dom: &Dom, id: NodeId, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        match &dom.nodes[id as usize].data {
            Data::Document => {}
            Data::Doctype { name, public_id, system_id } => {
                if public_id.is_empty() && system_id.is_empty() {
                    out.push_str(&format!("| {pad}<!DOCTYPE {name}>\n"));
                } else {
                    out.push_str(&format!("| {pad}<!DOCTYPE {name} \"{public_id}\" \"{system_id}\">\n"));
                }
            }
            Data::Comment(c) => out.push_str(&format!("| {pad}<!-- {c} -->\n")),
            Data::Text(t) | Data::CData(t) => out.push_str(&format!("| {pad}\"{t}\"\n")),
            Data::Pi { target, data } => out.push_str(&format!("| {pad}<?{target} {data}?>\n")),
            Data::Element { name, attrs } => {
                let prefix = match dom.ns.get(&id).and_then(|(n, _)| n.as_deref()) {
                    Some(SVG_NS) => "svg ",
                    Some(MATHML_NS) => "math ",
                    _ => "",
                };
                out.push_str(&format!("| {pad}<{prefix}{name}>\n"));
                let named = dom.attr_ns.get(&id);
                let mut list: Vec<(String, &str)> = attrs
                    .iter()
                    .map(|(k, v)| {
                        let shown = match named.and_then(|l| l.iter().find(|(q, _, _)| **q == **k)) {
                            Some((q, _, Some(p))) => format!("{p} {}", q.split_once(':').map_or(&**q, |(_, l)| l)),
                            Some((q, _, None)) => q.to_string(),
                            None => k.to_string(),
                        };
                        (shown, v.as_str())
                    })
                    .collect();
                list.sort();
                for (k, v) in list {
                    out.push_str(&format!("| {pad}  {k}=\"{v}\"\n"));
                }
                let template = prefix.is_empty() && &**name == "template";
                if template {
                    out.push_str(&format!("| {pad}  content\n"));
                }
                let kids = dom.contents.get(&id).map_or(dom.children(id), |&f| dom.children(f));
                for &c in kids {
                    walk(dom, c, depth + 1 + template as usize, out);
                }
                return;
            }
        }
        for &c in dom.children(id) {
            walk(dom, c, depth + 1, out);
        }
    }
    let mut out = String::new();
    for &c in dom.children(ROOT) {
        walk(dom, c, 0, &mut out);
    }
    out
}
