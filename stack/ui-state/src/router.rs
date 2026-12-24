//! Client-side routing. An app supplies the typed routes and components.
//! The browser owns web history. Other renderers can use [`History`].

use std::collections::BTreeSet;
use crate::layouts::{Layout, wrap};
use std::str::FromStr;
use ui::element::Element;

/// Implement this on an enum, matching patterns such as `["blog", id]` and
/// parsing each parameter into its field type. Segments are decoded text.
pub trait Route: Sized + Eq {
    fn from_segments(segments: &[&str]) -> Option<Self>;
    fn segments(&self) -> Vec<String>;
    fn view(&self) -> Element;
    fn not_found(path: &str) -> Element;

    /// The page, or why it cannot be shown (a post that is gone, a page
    /// the visitor may not see). By default, `view`.
    fn render(&self) -> Result<Element, PageError> {
        Ok(self.view())
    }

    /// This route's page for `error`. By default, its status and message.
    fn error_view(&self, error: &PageError) -> Element {
        Element::text(&format!("{} {}", error.status(), error.message()))
    }

    /// Fill in typed fields after matching the path. By default the route
    /// ignores the query and fragment, even when they are malformed.
    fn with_params(self, _params: Params<'_>) -> Result<Self, ParamError> {
        Ok(self)
    }

    /// Query names and values in link order, before escaping.
    fn query(&self) -> Vec<(&str, String)> {
        Vec::new()
    }

    /// Fragment text without the leading `#`.
    fn fragment(&self) -> Option<String> {
        None
    }
    /// Another route to show instead, such as an old path's new home.
    /// Navigation follows it in place of this one (the redirected-from
    /// route does not stay in history), and a server answers it with a
    /// redirect. A chain longer than `MAX_REDIRECTS` is a loop.
    fn redirect(&self) -> Option<Self> {
        None
    }

    /// The layouts this route's page is drawn in, outermost first, each
    /// with one `outlet()` for what is inside it. Routes that give a
    /// layout the same name share it, and it stays while going between
    /// them. By default, none.
    fn layouts(&self) -> Vec<Layout> {
        Vec::new()
    }
}

/// An empty or malformed name, a repeated field, or a value that could
/// not be decoded or parsed. Query errors identify the requested field.
#[derive(Debug, PartialEq, Eq)]
pub enum ParamError {
    BadName,
    Duplicate(String),
    Query(String),
    Fragment,
}

/// Read fields on demand. Split delimiters before decoding so escaped
/// separators are data, and keep an empty value distinct from no value.
pub struct Params<'a> {
    query: &'a str,
    fragment: Option<&'a str>,
}

impl Params<'_> {
    /// Query names and values use form encoding. A raw `+` means a space.
    pub fn query<T: FromStr>(&self, name: &str) -> Result<Option<T>, ParamError> {
        let mut found = None;
        for pair in self.query.split('&').filter(|s| !s.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if key.is_empty() {
                return Err(ParamError::BadName);
            }
            if decode(key, true).ok_or(ParamError::BadName)? != name {
                continue;
            }
            if found.is_some() {
                return Err(ParamError::Duplicate(name.into()));
            }
            found = Some(value);
        }
        found
            .map(|value| {
                decode(value, true)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| ParamError::Query(name.into()))
            })
            .transpose()
    }

    /// Fragments have no form encoding. A raw `+` is a literal plus.
    pub fn fragment<T: FromStr>(&self) -> Result<Option<T>, ParamError> {
        self.fragment
            .map(|raw| {
                decode(raw, false)
                    .and_then(|s| s.parse().ok())
                    .ok_or(ParamError::Fragment)
            })
            .transpose()
    }
}

/// Why a route's page cannot be shown, with the status a server answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageError {
    status: u16,
    message: String,
}

impl PageError {
    /// A `status` outside 400 to 599 is taken as 500, so an error page is
    /// never answered as a success or a redirect.
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        let status = if (400..=599).contains(&status) { status } else { 500 };
        Self { status, message: message.into() }
    }

    pub fn status(&self) -> u16 {
        self.status
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Location<R> {
    Page(R),
    NotFound(String),
}

impl<R: Route> Location<R> {
    /// Render an invalid parameter through the existing not-found page.
    /// Use `try_parse` to handle the error separately.
    pub fn parse(url: &str) -> Self {
        Self::try_parse(url).unwrap_or_else(|_| Self::NotFound(path_only(url).to_owned()))
    }

    /// Match the path first. An unknown path gives `Ok(NotFound(...))`
    /// even if its query or fragment would be invalid for another route.
    pub fn try_parse(url: &str) -> Result<Self, ParamError> {
        let path = path_only(url);
        let Some(route) = resolve::<R>(path) else {
            return Ok(Self::NotFound(path.to_owned()));
        };
        let suffix = &url[path.len()..];
        let (query, fragment) = match suffix.split_once('#') {
            Some((query, fragment)) => (query, Some(fragment)),
            None => (suffix, None),
        };
        route
            .with_params(Params {
                query: query.strip_prefix('?').unwrap_or(""),
                fragment,
            })
            .map(Self::Page)
    }

    pub fn view(&self) -> Element {
        self.page().1
    }

    /// The location a redirect chain ends at. A chain longer than
    /// `MAX_REDIRECTS`, or one that reaches a route with no link, is
    /// `BadLink`: it has no page to show.
    pub fn redirected(self) -> Result<Self, BadLink> {
        let mut location = self;
        for _ in 0..=MAX_REDIRECTS {
            let next = match &location {
                Self::Page(route) => route.redirect(),
                Self::NotFound(_) => None,
            };
            let Some(next) = next else { return Ok(location) };
            href(&next)?;
            location = Self::Page(next);
        }
        Err(BadLink)
    }

    /// The URL of this location: the route's link, or the path not found.
    pub fn url(&self) -> String {
        match self {
            Self::Page(route) => href(route).unwrap_or_else(|_| "/".to_owned()),
            Self::NotFound(path) => path.clone(),
        }
    }

    /// The status a server answers with, and the page: 200 and the route's
    /// page; 404 and the not-found page; or a route's `PageError` status
    /// and that route's error page. A route's page and error page are
    /// drawn inside its layouts; a layout without exactly one outlet is a
    /// 500 that names it.
    pub fn page(&self) -> (u16, Element) {
        match self {
            Self::Page(route) => {
                let (status, page) = match route.render() {
                    Ok(page) => (200, page),
                    Err(error) => (error.status(), route.error_view(&error)),
                };
                match wrap(&route.layouts(), page) {
                    Ok(page) => (status, page),
                    Err(error) => (500, Element::text(&format!("500 layout {} has {} outlets", error.layout, error.outlets))),
                }
            }
            Self::NotFound(path) => (404, R::not_found(path)),
        }
    }

    /// The names of the layouts this location's page is drawn in,
    /// outermost first, for `Frames::show`.
    pub fn layout_names(&self) -> Vec<String> {
        match self {
            Self::Page(route) => route.layouts().into_iter().map(|layout| layout.name).collect(),
            Self::NotFound(_) => Vec::new(),
        }
    }
}

fn path_only(url: &str) -> &str {
    &url[..url.find(['?', '#']).unwrap_or(url.len())]
}

fn resolve<R: Route>(path: &str) -> Option<R> {
    let rest = path.strip_prefix('/')?;
    if rest.is_empty() {
        return R::from_segments(&[]);
    }
    let segments = rest.split('/').map(segment).collect::<Option<Vec<_>>>()?;
    let parts: Vec<_> = segments.iter().map(String::as_str).collect();
    R::from_segments(&parts)
}

fn segment(raw: &str) -> Option<String> {
    let text = decode(raw, false)?;
    // A backslash separates a Windows path, literally or escaped.
    if text.contains('\\') {
        return None;
    }
    // Browsers collapse dot segments, even when the dots are escaped.
    match text.as_str() {
        "" | "." | ".." => None,
        _ => Some(text),
    }
}

/// The text of a percent-encoded path. A broken escape, a control character or text that is not UTF-8 has none.
pub fn path_text(raw: &str) -> Option<String> {
    decode(raw, false)
}

fn decode(raw: &str, form: bool) -> Option<String> {
    let mut bytes = raw.bytes();
    let mut out = Vec::with_capacity(raw.len());
    while let Some(b) = bytes.next() {
        let byte = match b {
            b'%' => {
                let hi = char::from(bytes.next()?).to_digit(16)?;
                let lo = char::from(bytes.next()?).to_digit(16)?;
                (hi * 16 + lo) as u8
            }
            b'+' if form => b' ',
            _ => b,
        };
        // Checked after decoding too: an escape must not smuggle a control in.
        // Form query values carry ordinary text (tab and line breaks from a
        // textarea); paths, fragments and other controls stay refused.
        let control = byte < 0x20 || byte == 0x7f;
        if control && !(form && matches!(byte, b'\t' | b'\n' | b'\r')) {
            return None;
        }
        out.push(byte);
    }
    String::from_utf8(out).ok()
}

fn encode(out: &mut String, part: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in part.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
}

/// The most redirects one navigation follows.
pub const MAX_REDIRECTS: usize = 8;

/// The variant has no representable path or its path selects another route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadLink;

/// Build a rooted link, escaping each parameter separately. Check the
/// inverse mapping too: e.g. a post slug "new" might select the editor.
pub fn href<R: Route>(route: &R) -> Result<String, BadLink> {
    let mut path = String::from("/");
    for (i, part) in route.segments().iter().enumerate() {
        if part.is_empty() {
            return Err(BadLink);
        }
        if i != 0 {
            path.push('/');
        }
        encode(&mut path, part);
    }
    let mut names = BTreeSet::new();
    for (name, value) in route.query() {
        if name.is_empty() || !names.insert(name) {
            return Err(BadLink);
        }
        path.push(if names.len() == 1 { '?' } else { '&' });
        encode(&mut path, name);
        path.push('=');
        encode(&mut path, &value);
    }
    if let Some(fragment) = route.fragment() {
        path.push('#');
        encode(&mut path, &fragment);
    }
    if !matches!(Location::<R>::try_parse(&path), Ok(Location::Page(ref page)) if page == route) {
        return Err(BadLink);
    }
    Ok(path)
}

/// Where a renderer puts the view after showing the current entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// The top left: a new page with no fragment.
    Top,
    /// The element with this id: a new page with a fragment.
    Fragment(String),
    /// Where the page was when it was left: back, forward, or a reload.
    At { x: u32, y: u32 },
}

/// History for renderers without browser history. Always has a current page.
/// Each entry keeps the scroll offset it had when it was left.
pub struct History<R> {
    entries: Vec<Location<R>>,
    scrolls: Vec<Option<(u32, u32)>>,
    index: usize,
}

impl<R: Route> History<R> {
    /// Starts at `url`, after its redirects. A redirect loop starts at the
    /// not-found page of the path asked for.
    pub fn new(url: &str) -> Self {
        let location = Location::parse(url).redirected().unwrap_or_else(|_| Location::NotFound(path_only(url).to_owned()));
        Self { entries: vec![location], scrolls: vec![None], index: 0 }
    }

    /// Keeps the current entry's scroll offset, to come back to. A
    /// renderer calls it as the page scrolls, or at least before leaving.
    pub fn remember_scroll(&mut self, x: u32, y: u32) {
        self.scrolls[self.index] = Some((x, y));
    }

    /// Where to scroll once the current entry is shown: where it was left,
    /// if it was; else its fragment's element; else the top.
    pub fn scroll(&self) -> Scroll {
        if let Some((x, y)) = self.scrolls[self.index] {
            return Scroll::At { x, y };
        }
        match &self.entries[self.index] {
            Location::Page(route) => route.fragment().map_or(Scroll::Top, Scroll::Fragment),
            Location::NotFound(_) => Scroll::Top,
        }
    }

    /// The URL of every entry, oldest first, and which one is current.
    pub fn urls(&self) -> (Vec<String>, usize) {
        (self.entries.iter().map(Location::url).collect(), self.index)
    }

    /// Goes to a rooted URL, such as a link's `href`, after its redirects.
    /// A path no route matches is a not-found entry, as in a browser.
    pub fn navigate(&mut self, url: &str) -> Result<(), BadLink> {
        if !url.starts_with('/') {
            return Err(BadLink);
        }
        let location = Location::parse(url).redirected()?;
        self.add(location);
        Ok(())
    }

    /// Shows `route` in place of the current entry, as after signing in.
    pub fn replace(&mut self, route: R) -> Result<(), BadLink> {
        href(&route)?;
        self.entries[self.index] = Location::Page(route).redirected()?;
        self.scrolls[self.index] = None;
        Ok(())
    }

    fn add(&mut self, location: Location<R>) {
        self.entries.truncate(self.index + 1);
        self.scrolls.truncate(self.index + 1);
        self.entries.push(location);
        self.scrolls.push(None);
        self.index += 1;
    }

    pub fn current(&self) -> &Location<R> {
        &self.entries[self.index]
    }

    /// A successful push after going back replaces the forward branch.
    pub fn push(&mut self, route: R) -> Result<(), BadLink> {
        href(&route)?;
        let location = Location::Page(route).redirected()?;
        self.add(location);
        Ok(())
    }

    pub fn back(&mut self) -> bool {
        if self.index == 0 {
            return false;
        }
        self.index -= 1;
        true
    }

    pub fn forward(&mut self) -> bool {
        if self.index + 1 == self.entries.len() {
            return false;
        }
        self.index += 1;
        true
    }
}
