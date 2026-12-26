//! The `markup!` macro: write an element tree the way HTML reads.
//!
//! Owns: the macro, the known tag and attribute names it checks at compile
//! time, and the `Builder` its expansion fills in.
//! Never absorbs: rendering, diffing, or name rules (those stay in
//! `element.rs`, which every tree built here still goes through).
//!
//! ```text
//! markup!(ul { class: "todo",
//!     for item in &items {
//!         li { key: item.id, class: if item.done { "done" } else { "open" },
//!             { item.text.as_str() }
//!         }
//!     }
//!     if items.is_empty() { li { "Nothing to do" } }
//! })
//! ```
//!
//! A tag is an identifier followed by braces. Inside, attributes come as
//! `name: value,` and children as text literals, `{ expression }`, nested
//! tags, `if`, `if let`, `for` and `match`. It is plain `macro_rules!`, so
//! there is nothing to parse at run time: the expansion is the same chain of
//! `Node` calls a tree built by hand makes, and it returns the same
//! `Result<Element, BuildError>`.
//!
//! What the compiler refuses, pointing at the markup:
//! - an unknown tag or attribute: each name is a constant in [`tag`] or
//!   [`attr`], so a typo is "cannot find value `clas`", with a suggestion;
//! - a value of a type that is not an attribute value ([`AttrValue`]) or a
//!   child ([`IntoChildren`]).
//!
//! `..attrs` spreads a component's caller-given [`crate::props::Attrs`]
//! onto the tag: the tag's own attributes win, and `class` joins both.
//!
//! `island: ...` makes the tag an island ([`crate::island`]): the one part of
//! a static page that the browser gets code for.
//!
//! Names that are Rust keywords are written raw: `r#type`, `r#for`,
//! `r#loop`, `r#async`, `r#use`. Names with a dash use `_` (`aria_label`,
//! `http_equiv`). Any other name, such as `data-id`, is written as a string,
//! `"data-id": value`, and checked when the tree is built instead.
//!
//! Text is escaped when rendered, like every `Element::Text`: no value can
//! become markup. Long conditions are read one token at a time, so a page
//! that reaches the recursion limit needs `#![recursion_limit = "256"]`.

use crate::element::{BuildError, Element, Node};
use crate::island::Island;

/// The tags `markup!` accepts. Each constant is the name the node gets.
#[allow(non_upper_case_globals)]
pub mod tag {
    macro_rules! names {
        ($($name:ident = $value:literal),* $(,)?) => {
            $(pub const $name: &str = $value;)*
            /// Every tag above, for tools that translate HTML.
            pub const ALL: &[&str] = &[$($value),*];
        };
    }
    names! {
        html = "html", head = "head", body = "body", title = "title", meta = "meta", link = "link",
        style = "style", script = "script", noscript = "noscript", base = "base", main = "main",
        header = "header", footer = "footer", nav = "nav", section = "section", article = "article",
        aside = "aside", h1 = "h1", h2 = "h2", h3 = "h3", h4 = "h4", h5 = "h5", h6 = "h6",
        hgroup = "hgroup", address = "address", search = "search", p = "p", hr = "hr", pre = "pre",
        blockquote = "blockquote", ol = "ol", ul = "ul", li = "li", menu = "menu", dl = "dl",
        dt = "dt", dd = "dd", figure = "figure", figcaption = "figcaption", div = "div", a = "a",
        em = "em", strong = "strong", small = "small", s = "s", cite = "cite", q = "q", dfn = "dfn",
        abbr = "abbr", code = "code", var = "var", samp = "samp", kbd = "kbd", sub = "sub",
        sup = "sup", i = "i", b = "b", u = "u", mark = "mark", span = "span", br = "br",
        wbr = "wbr", time = "time", data = "data", ins = "ins", del = "del", img = "img",
        picture = "picture", source = "source", iframe = "iframe", embed = "embed",
        object = "object", video = "video", audio = "audio", track = "track", canvas = "canvas",
        map = "map", area = "area", table = "table", caption = "caption", colgroup = "colgroup",
        col = "col", tbody = "tbody", thead = "thead", tfoot = "tfoot", tr = "tr", td = "td",
        th = "th", form = "form", label = "label", input = "input", button = "button",
        select = "select", datalist = "datalist", optgroup = "optgroup", option = "option",
        textarea = "textarea", output = "output", progress = "progress", meter = "meter",
        fieldset = "fieldset", legend = "legend", details = "details", summary = "summary",
        dialog = "dialog", template = "template", slot = "slot",
        svg = "svg", g = "g", path = "path", circle = "circle", ellipse = "ellipse",
        line = "line", polyline = "polyline", polygon = "polygon", rect = "rect", text = "text",
        tspan = "tspan", defs = "defs", r#use = "use", symbol = "symbol", marker = "marker",
        image = "image", stop = "stop", pattern = "pattern", filter = "filter",
        linearGradient = "linearGradient", radialGradient = "radialGradient",
        clipPath = "clipPath", mask = "mask", foreignObject = "foreignObject",
        textPath = "textPath", animate = "animate", animateTransform = "animateTransform",
    }
}

/// The attributes `markup!` accepts by name. Each constant is the name the
/// attribute gets.
#[allow(non_upper_case_globals)]
pub mod attr {
    macro_rules! names {
        ($($name:ident = $value:literal),* $(,)?) => {
            $(pub const $name: &str = $value;)*
            /// Every attribute above, for tools that translate HTML.
            pub const ALL: &[&str] = &[$($value),*];
        };
    }
    names! {
        // Global attributes
        id = "id", class = "class", style = "style", title = "title", lang = "lang", dir = "dir",
        hidden = "hidden", tabindex = "tabindex", role = "role", draggable = "draggable",
        contenteditable = "contenteditable", spellcheck = "spellcheck", translate = "translate",
        accesskey = "accesskey", autofocus = "autofocus", inert = "inert", slot = "slot",
        part = "part", nonce = "nonce", popover = "popover", popovertarget = "popovertarget",
        enterkeyhint = "enterkeyhint", inputmode = "inputmode", is = "is",
        // Accessibility
        aria_label = "aria-label", aria_labelledby = "aria-labelledby",
        aria_describedby = "aria-describedby", aria_hidden = "aria-hidden",
        aria_expanded = "aria-expanded", aria_selected = "aria-selected",
        aria_checked = "aria-checked", aria_disabled = "aria-disabled",
        aria_required = "aria-required", aria_invalid = "aria-invalid", aria_live = "aria-live",
        aria_current = "aria-current", aria_controls = "aria-controls",
        aria_haspopup = "aria-haspopup", aria_pressed = "aria-pressed",
        aria_valuenow = "aria-valuenow", aria_valuemin = "aria-valuemin",
        aria_valuemax = "aria-valuemax", aria_valuetext = "aria-valuetext",
        aria_modal = "aria-modal", aria_busy = "aria-busy", aria_level = "aria-level",
        aria_orientation = "aria-orientation", aria_owns = "aria-owns",
        aria_activedescendant = "aria-activedescendant",
        // Forms
        name = "name", value = "value", r#type = "type", placeholder = "placeholder",
        disabled = "disabled", required = "required", readonly = "readonly", checked = "checked",
        selected = "selected", multiple = "multiple", min = "min", max = "max", step = "step",
        minlength = "minlength", maxlength = "maxlength", pattern = "pattern",
        autocomplete = "autocomplete", action = "action", method = "method", enctype = "enctype",
        novalidate = "novalidate", r#for = "for", form = "form", formaction = "formaction",
        size = "size", rows = "rows", cols = "cols", wrap = "wrap", label = "label",
        accept = "accept", list = "list", low = "low", high = "high", optimum = "optimum",
        // Links, media and embedding
        href = "href", target = "target", rel = "rel", download = "download", hreflang = "hreflang",
        src = "src", alt = "alt", width = "width", height = "height", loading = "loading",
        decoding = "decoding", srcset = "srcset", sizes = "sizes", controls = "controls",
        autoplay = "autoplay", r#loop = "loop", muted = "muted", poster = "poster",
        preload = "preload", playsinline = "playsinline", crossorigin = "crossorigin",
        integrity = "integrity", referrerpolicy = "referrerpolicy", sandbox = "sandbox",
        allow = "allow", allowfullscreen = "allowfullscreen", usemap = "usemap",
        kind = "kind", srclang = "srclang", default = "default", coords = "coords", shape = "shape",
        // The head and scripts
        charset = "charset", content = "content", http_equiv = "http-equiv", media = "media",
        r#async = "async", defer = "defer", nomodule = "nomodule", blocking = "blocking",
        // Tables, lists, text
        colspan = "colspan", rowspan = "rowspan", headers = "headers", scope = "scope",
        span = "span", abbr = "abbr", open = "open", datetime = "datetime", cite = "cite",
        start = "start", reversed = "reversed",
        // SVG
        xmlns = "xmlns", viewBox = "viewBox", preserveAspectRatio = "preserveAspectRatio",
        fill = "fill", fill_opacity = "fill-opacity", fill_rule = "fill-rule",
        stroke = "stroke", stroke_width = "stroke-width", stroke_linecap = "stroke-linecap",
        stroke_linejoin = "stroke-linejoin", stroke_dasharray = "stroke-dasharray",
        stroke_opacity = "stroke-opacity", opacity = "opacity", transform = "transform",
        d = "d", cx = "cx", cy = "cy", r = "r", rx = "rx", ry = "ry", x = "x", y = "y",
        x1 = "x1", y1 = "y1", x2 = "x2", y2 = "y2", dx = "dx", dy = "dy", points = "points",
        offset = "offset", stop_color = "stop-color", stop_opacity = "stop-opacity",
        text_anchor = "text-anchor", dominant_baseline = "dominant-baseline",
        font_size = "font-size", font_family = "font-family", font_weight = "font-weight",
        clip_path = "clip-path", mask = "mask", marker_end = "marker-end",
        gradientUnits = "gradientUnits", pathLength = "pathLength", attributeName = "attributeName",
        dur = "dur", repeatCount = "repeatCount", from = "from", to = "to", values = "values",
    }
}

/// A value an attribute can take. `None` leaves the attribute out, so
/// `true` writes a boolean attribute and `false` omits it.
pub trait AttrValue {
    fn into_attr(self) -> Option<String>;
}

impl AttrValue for &str {
    fn into_attr(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl AttrValue for String {
    fn into_attr(self) -> Option<String> {
        Some(self)
    }
}

impl AttrValue for &String {
    fn into_attr(self) -> Option<String> {
        Some(self.clone())
    }
}

impl AttrValue for char {
    fn into_attr(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl AttrValue for bool {
    fn into_attr(self) -> Option<String> {
        if self { Some(String::new()) } else { None }
    }
}

impl<T: AttrValue> AttrValue for Option<T> {
    fn into_attr(self) -> Option<String> {
        self.and_then(AttrValue::into_attr)
    }
}

macro_rules! numbers {
    ($($t:ty),*) => {$(
        impl AttrValue for $t {
            fn into_attr(self) -> Option<String> {
                Some(self.to_string())
            }
        }
        impl IntoChildren for $t {
            fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
                out.push(Element::Text(self.to_string()));
                Ok(())
            }
        }
    )*};
}

/// What can stand as a child: an element, text, a number, or a list,
/// option or result of those. Text is escaped when rendered.
pub trait IntoChildren {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError>;
}

numbers!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64);

impl IntoChildren for Element {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
        out.push(self);
        Ok(())
    }
}

impl IntoChildren for &str {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
        out.push(Element::text(self));
        Ok(())
    }
}

impl IntoChildren for String {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
        out.push(Element::Text(self));
        Ok(())
    }
}

impl IntoChildren for &String {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
        out.push(Element::text(self));
        Ok(())
    }
}

impl IntoChildren for char {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
        out.push(Element::Text(self.to_string()));
        Ok(())
    }
}

impl<T: IntoChildren> IntoChildren for Vec<T> {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
        self.into_iter().try_for_each(|child| child.into_children(out))
    }
}

impl<T: IntoChildren> IntoChildren for Option<T> {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
        self.map_or(Ok(()), |child| child.into_children(out))
    }
}

impl<T: IntoChildren> IntoChildren for Result<T, BuildError> {
    fn into_children(self, out: &mut Vec<Element>) -> Result<(), BuildError> {
        self?.into_children(out)
    }
}

/// What one tag of a `markup!` expansion collects before it becomes a node.
/// The first error is kept and returned by `finish`.
pub struct Builder {
    tag: &'static str,
    key: Option<String>,
    attrs: Vec<(String, String)>,
    spread: Vec<(String, String)>,
    children: Vec<Element>,
    island: Option<String>,
    error: Option<BuildError>,
}

impl Builder {
    pub fn new(tag: &'static str) -> Builder {
        Builder { tag, key: None, attrs: Vec::new(), spread: Vec::new(), children: Vec::new(), island: None, error: None }
    }

    pub fn key(&mut self, key: impl std::fmt::Display) {
        self.key = Some(key.to_string());
    }

    pub fn attr(&mut self, name: &str, value: impl AttrValue) {
        if let Some(value) = value.into_attr() {
            self.attrs.push((name.to_string(), value));
        }
    }

    /// A caller's extra attributes (`..attrs`), merged in `finish` wherever
    /// they were written: a name the tag already has keeps the tag's value,
    /// except `class`, which gains the caller's classes after its own.
    pub fn spread(&mut self, attrs: &crate::props::Attrs) {
        for (name, value) in attrs.iter() {
            self.spread.push((name.to_string(), value.to_string()));
        }
    }

    pub fn child(&mut self, child: impl IntoChildren) {
        if let Err(error) = child.into_children(&mut self.children)
            && self.error.is_none()
        {
            self.error = Some(error);
        }
    }

    /// Makes this tag an island (`island: ...`): the island's attributes, and
    /// its view as the only child.
    pub fn island(&mut self, island: Result<Island, BuildError>) {
        match island {
            Ok(island) => {
                self.island = Some(island.name().to_owned());
                let (attrs, view) = island.into_parts();
                self.attrs.extend(attrs);
                self.children.push(view);
            }
            Err(error) => {
                self.error.get_or_insert(error);
            }
        }
    }

    /// The node, built with the same checks as by hand: names, repeated
    /// attributes, children of void tags and repeated keys.
    pub fn finish(mut self) -> Result<Element, BuildError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if let Some(name) = &self.island
            && self.children.len() != 1
        {
            return Err(BuildError::Island(format!(
                "the tag of island `{name}` holds other children: draw them in the island's view, or beside that tag"
            )));
        }
        for (name, value) in std::mem::take(&mut self.spread) {
            match self.attrs.iter_mut().find(|(have, _)| *have == name) {
                Some((_, own)) if name == "class" => {
                    own.push(' ');
                    own.push_str(&value);
                }
                Some(_) => {}
                None => self.attrs.push((name, value)),
            }
        }
        let mut node = Node::new(self.tag)?;
        if let Some(key) = &self.key {
            node = node.key(key);
        }
        for (name, value) in &self.attrs {
            node = node.attr(name, value)?;
        }
        Ok(Element::node(node.with_children(self.children)?))
    }
}

/// Builds an element tree from markup; see the module documentation.
#[macro_export]
macro_rules! markup {
    ($tag:ident { $($body:tt)* }) => {{
        let mut builder = $crate::markup::Builder::new($crate::markup::tag::$tag);
        $crate::markup!(@body builder; $($body)*);
        builder.finish()
    }};

    // The body: attributes and children, read from the front.
    (@body $b:ident;) => {};
    (@body $b:ident; , $($rest:tt)*) => {
        $crate::markup!(@body $b; $($rest)*);
    };
    (@body $b:ident; key : $value:expr $(, $($rest:tt)*)?) => {
        $b.key($value);
        $crate::markup!(@body $b; $($($rest)*)?);
    };
    (@body $b:ident; island : $value:expr $(, $($rest:tt)*)?) => {
        $b.island($value);
        $crate::markup!(@body $b; $($($rest)*)?);
    };
    (@body $b:ident; $name:ident : $value:expr $(, $($rest:tt)*)?) => {
        $b.attr($crate::markup::attr::$name, $value);
        $crate::markup!(@body $b; $($($rest)*)?);
    };
    (@body $b:ident; $name:literal : $value:expr $(, $($rest:tt)*)?) => {
        $b.attr($name, $value);
        $crate::markup!(@body $b; $($($rest)*)?);
    };
    (@body $b:ident; .. $spread:expr $(, $($rest:tt)*)?) => {
        $b.spread(&$spread);
        $crate::markup!(@body $b; $($($rest)*)?);
    };
    (@body $b:ident; if $($rest:tt)*) => {
        $crate::markup!(@if $b; [] $($rest)*);
    };
    (@body $b:ident; for $pat:pat in $($rest:tt)*) => {
        $crate::markup!(@for $b; ($pat) [] $($rest)*);
    };
    (@body $b:ident; match $($rest:tt)*) => {
        $crate::markup!(@match $b; [] $($rest)*);
    };
    (@body $b:ident; $text:literal $($rest:tt)*) => {
        $b.child($text);
        $crate::markup!(@body $b; $($rest)*);
    };
    (@body $b:ident; { $child:expr } $($rest:tt)*) => {
        $b.child($child);
        $crate::markup!(@body $b; $($rest)*);
    };
    (@body $b:ident; $tag:ident { $($inner:tt)* } $($rest:tt)*) => {
        $b.child($crate::markup!($tag { $($inner)* }));
        $crate::markup!(@body $b; $($rest)*);
    };

    // `if`: the condition is every token up to the first brace group.
    (@if $b:ident; [$($cond:tt)+] { $($then:tt)* } else { $($else:tt)* } $($rest:tt)*) => {
        if $($cond)+ {
            $crate::markup!(@body $b; $($then)*);
        } else {
            $crate::markup!(@body $b; $($else)*);
        }
        $crate::markup!(@body $b; $($rest)*);
    };
    (@if $b:ident; [$($cond:tt)+] { $($then:tt)* } $($rest:tt)*) => {
        if $($cond)+ {
            $crate::markup!(@body $b; $($then)*);
        }
        $crate::markup!(@body $b; $($rest)*);
    };
    (@if $b:ident; [$($cond:tt)*] $next:tt $($rest:tt)*) => {
        $crate::markup!(@if $b; [$($cond)* $next] $($rest)*);
    };

    // `for`: the iterator is every token up to the first brace group.
    (@for $b:ident; ($pat:pat) [$($iter:tt)+] { $($body:tt)* } $($rest:tt)*) => {
        for $pat in $($iter)+ {
            $crate::markup!(@body $b; $($body)*);
        }
        $crate::markup!(@body $b; $($rest)*);
    };
    (@for $b:ident; ($pat:pat) [$($iter:tt)*] $next:tt $($rest:tt)*) => {
        $crate::markup!(@for $b; ($pat) [$($iter)* $next] $($rest)*);
    };

    // `match`: each arm's body is markup in braces.
    (@match $b:ident; [$($scrutinee:tt)+]
        { $($arm:pat $(if $guard:expr)? => { $($body:tt)* } $(,)?)* } $($rest:tt)*) => {
        match $($scrutinee)+ {
            $($arm $(if $guard)? => {
                $crate::markup!(@body $b; $($body)*);
            })*
        }
        $crate::markup!(@body $b; $($rest)*);
    };
    (@match $b:ident; [$($scrutinee:tt)*] $next:tt $($rest:tt)*) => {
        $crate::markup!(@match $b; [$($scrutinee)* $next] $($rest)*);
    };
}
