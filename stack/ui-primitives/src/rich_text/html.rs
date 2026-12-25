//! Pasted HTML, read down to what a rich text knows.
//!
//! Owns: the reader. It builds blocks, runs and checked links from the few
//! elements it knows. Nothing of the HTML is kept as markup: what comes out
//! is text, so what it reads wrongly shows as odd text and can do nothing.
//!
//! | In the HTML | What becomes of it |
//! |---|---|
//! | `p`, `div`, `h1` to `h6`, `li`, `tr` and other blocks | Where a block ends; the kind of the next |
//! | `b`, `strong`, `i`, `em`; in their `style` and that of `span`, `font-weight` and `font-style` | Bold, italic |
//! | `a` | A link if [`Link::new`] takes its `href`, else its text |
//! | `br`; `pre` | A line break; line breaks and spaces kept |
//! | [`RAW`] and [`DROPPED`] elements, comments | Nothing |
//! | Any other element or attribute | Nothing; the text inside stays |
//! | `<` that begins no tag | Text |
//!
//! It goes forward only, looks at most [`MAX_NAME`] bytes ahead of what it
//! has taken, and has no recursion, so its time is linear in the length and
//! nesting costs nothing. A tag, comment or raw element that doesn't end
//! takes the rest with it.

use super::document::{Block, Kind, Level, List, Marks, Refused, Run, MAX_CHARACTERS, MAX_PIECES};
use super::link::{Link, MAX_ADDRESS};

/// The longest HTML that is read, in bytes.
pub const MAX_HTML: usize = 4 * 1024 * 1024;

/// How many open elements for bold and italic are followed, and how many
/// lists. The text of those further in stays, without their marks.
const MAX_OPEN: usize = 100;

/// The longest name of a character (`&name;`) that is looked for.
const MAX_NAME: usize = 32;

/// Elements whose content is not HTML: it goes, up to their end tag.
const RAW: [&str; 9] =
    ["iframe", "noembed", "noframes", "noscript", "script", "style", "textarea", "title", "xmp"];

/// Elements that go with all that is inside them.
const DROPPED: [&str; 8] = ["audio", "canvas", "math", "object", "select", "svg", "template", "video"];

/// Elements that say whether text is bold or italic.
const INLINE: [&str; 5] = ["b", "em", "i", "span", "strong"];

/// Elements that stand on lines of their own, besides headings and lists.
const BLOCKS: [&str; 34] = [
    "address", "article", "aside", "blockquote", "body", "caption", "center", "dd", "details", "dialog", "div", "dl",
    "dt", "fieldset", "figcaption", "figure", "footer", "form", "header", "hgroup", "hr", "html", "legend", "li",
    "main", "nav", "p", "pre", "search", "section", "summary", "table", "tbody", "tr",
];

const LISTS: [&str; 4] = ["dir", "menu", "ol", "ul"];

/// The blocks that `html` holds.
pub(super) fn read(html: &str) -> Result<Vec<Block>, Refused> {
    if html.len() > MAX_HTML {
        return Err(Refused::HtmlTooLong);
    }
    let mut reader = Reader {
        html,
        at: 0,
        blocks: Vec::new(),
        block: Block::empty(Kind::Paragraph),
        space: false,
        heading: None,
        lists: Vec::new(),
        deeper_lists: 0,
        inline: Vec::new(),
        deeper_inline: 0,
        link: None,
        pre: 0,
        pre_starts: false,
        dropped: None,
        characters: 0,
        pieces: 0,
    };
    while reader.at < html.len() {
        reader.step();
        // Too much for any document: no need to read on. The last space or
        // break may still go, with its run and the address of its link.
        let pieces = reader.pieces + reader.block.runs().len();
        if reader.characters > MAX_CHARACTERS + MAX_ADDRESS + 1 || pieces > MAX_PIECES + 2 {
            return Err(Refused::DocumentFull);
        }
    }
    reader.end_block();
    Ok(reader.blocks)
}

/// A start or end tag: its name and the two attributes that count.
struct Tag<'a> {
    name: &'a str,
    href: Option<&'a str>,
    style: Option<&'a str>,
    /// It ends in `/>`, which closes only SVG and MathML.
    closed: bool,
}

/// An open element of [`INLINE`], and what it says of its text.
struct Inline {
    name: &'static str,
    bold: Option<bool>,
    italic: Option<bool>,
}

struct Reader<'a> {
    html: &'a str,
    at: usize,
    blocks: Vec<Block>,
    /// The block being read.
    block: Block,
    /// It ends in a space that is dropped if nothing follows.
    space: bool,
    heading: Option<Level>,
    lists: Vec<List>,
    /// Open lists beyond [`MAX_OPEN`].
    deeper_lists: usize,
    inline: Vec<Inline>,
    deeper_inline: usize,
    link: Option<Link>,
    /// How many `pre` are open.
    pre: usize,
    /// A line break here is the one after `<pre>`, which doesn't count.
    pre_starts: bool,
    /// The element of [`DROPPED`] that is being passed over, and how many
    /// of its name are open.
    dropped: Option<(String, usize)>,
    /// The characters read, with the addresses of links as a document
    /// counts them.
    characters: usize,
    /// The line breaks read, the blocks before this one, and their runs.
    pieces: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')
}

fn ends_name(b: u8) -> bool {
    is_space(b) || b == b'/' || b == b'>'
}

impl<'a> Reader<'a> {
    /// Reads the text up to the next `<`, or what begins with that.
    fn step(&mut self) {
        let html = self.html;
        let rest = &html[self.at..];
        let before = rest.find('<').unwrap_or(rest.len());
        if before > 0 {
            self.at += before;
            return self.text(&decode(&rest[..before]));
        }
        let mut next = rest.bytes().skip(1);
        match (next.next(), next.next()) {
            (Some(b'!'), Some(b'-')) if rest.starts_with("<!--") => self.at += 4 + comment(&rest[4..]),
            (Some(c), _) if c.is_ascii_alphabetic() => {
                if let Some(tag) = self.tag(self.at + 1) {
                    self.open(&tag);
                }
            }
            (Some(b'/'), Some(c)) if c.is_ascii_alphabetic() => {
                if let Some(tag) = self.tag(self.at + 2) {
                    self.close(&tag.name.to_ascii_lowercase());
                }
            }
            // `<!DOCTYPE html>`, `<![endif]>`, `<?xml version="1.0"?>`.
            (Some(b'!' | b'?'), Some(c)) if c.is_ascii_alphabetic() || c == b'[' => {
                self.at += rest.find('>').map_or(rest.len(), |end| end + 1);
            }
            _ => {
                self.at += 1;
                self.text("<");
            }
        }
    }

    /// Reads the tag whose name starts at `from`, and goes behind it. `None`
    /// if the HTML ends first.
    fn tag(&mut self, from: usize) -> Option<Tag<'a>> {
        let html = self.html;
        let bytes = html.as_bytes();
        let until = |from: usize, stop: &dyn Fn(u8) -> bool| {
            bytes[from.min(bytes.len())..].iter().position(|&b| stop(b)).map_or(bytes.len(), |n| from + n)
        };
        let mut at = until(from, &ends_name);
        let mut tag = Tag { name: &html[from..at], href: None, style: None, closed: false };
        self.at = bytes.len();
        loop {
            let start = until(at, &|b| !is_space(b) && b != b'/');
            tag.closed = start > at && bytes[start - 1] == b'/';
            if *bytes.get(start)? == b'>' {
                self.at = start + 1;
                return Some(tag);
            }
            at = until(start + 1, &|b| ends_name(b) || b == b'=');
            let name = &html[start..at];
            let mut value = "";
            let equals = until(at, &|b| !is_space(b));
            if bytes.get(equals) == Some(&b'=') {
                let open = until(equals + 1, &|b| !is_space(b));
                let quote = *bytes.get(open)?;
                if quote == b'"' || quote == b'\'' {
                    let end = until(open + 1, &|b| b == quote);
                    bytes.get(end)?;
                    (value, at) = (&html[open + 1..end], end + 1);
                } else {
                    at = until(open, &|b| is_space(b) || b == b'>');
                    value = &html[open..at];
                }
            }
            // Of an attribute written twice, the first counts.
            if name.eq_ignore_ascii_case("href") {
                tag.href = tag.href.or(Some(value));
            } else if name.eq_ignore_ascii_case("style") {
                tag.style = tag.style.or(Some(value));
            }
        }
    }

    fn open(&mut self, tag: &Tag) {
        let name = tag.name.to_ascii_lowercase();
        let name = name.as_str();
        self.pre_starts = false;
        let closed = tag.closed && (matches!(name, "svg" | "math") || self.dropped.is_some());
        if RAW.contains(&name) && !closed {
            return self.pass_raw(name);
        }
        if let Some((dropped, open)) = &mut self.dropped {
            *open += usize::from(dropped.as_str() == name && !closed);
            return;
        }
        if DROPPED.contains(&name) {
            self.dropped = (!closed).then(|| (name.to_string(), 1));
            return;
        }
        if let Some(name) = INLINE.iter().find(|inline| **inline == name) {
            return self.open_inline(name, tag.style);
        }
        match name {
            "plaintext" => self.at = self.html.len(),
            "a" => self.link = tag.href.and_then(|href| Link::new(&decode(href))),
            "br" => self.line_break(),
            // The cells of a row are one line.
            "td" | "th" => self.text(" "),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.heading = Some(Level::new(name.as_bytes()[1] - b'0'));
                self.end_block();
            }
            _ if LISTS.contains(&name) => {
                if self.lists.len() < MAX_OPEN {
                    self.lists.push(if name == "ol" { List::Numbered } else { List::Bulleted });
                } else {
                    self.deeper_lists += 1;
                }
                self.end_block();
            }
            _ if BLOCKS.contains(&name) => {
                self.end_block();
                if name == "pre" {
                    (self.pre, self.pre_starts) = (self.pre + 1, true);
                } else if name == "li" && self.lists.is_empty() {
                    self.block.kind = Kind::Item(List::Bulleted);
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        if let Some((dropped, open)) = &mut self.dropped {
            *open -= usize::from(dropped.as_str() == name);
            if *open == 0 {
                self.dropped = None;
            }
            return;
        }
        match name {
            "a" => self.link = None,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.heading = None;
                self.end_block();
            }
            _ if INLINE.contains(&name) => {
                if self.deeper_inline > 0 {
                    self.deeper_inline -= 1;
                } else if let Some(at) = self.inline.iter().rposition(|open| open.name == name) {
                    self.inline.remove(at);
                }
            }
            _ if LISTS.contains(&name) => {
                if self.deeper_lists > 0 {
                    self.deeper_lists -= 1;
                } else {
                    self.lists.pop();
                }
                self.end_block();
            }
            _ if BLOCKS.contains(&name) => {
                self.pre = self.pre.saturating_sub(usize::from(name == "pre"));
                self.end_block();
            }
            _ => {}
        }
    }

    fn open_inline(&mut self, name: &'static str, style: Option<&str>) {
        if self.inline.len() == MAX_OPEN {
            self.deeper_inline += 1;
            return;
        }
        let (bold, italic) = style.map_or((None, None), |style| weight_and_slant(&decode(style)));
        self.inline.push(Inline {
            name,
            bold: bold.or(matches!(name, "b" | "strong").then_some(true)),
            italic: italic.or(matches!(name, "i" | "em").then_some(true)),
        });
    }

    /// Goes behind the end tag of a raw element, or to the end.
    fn pass_raw(&mut self, name: &str) {
        while let Some(found) = self.html[self.at..].find("</") {
            let start = self.at + found + 2;
            self.at = start;
            let end = start + name.len();
            let same = self.html.get(start..end).is_some_and(|other| other.eq_ignore_ascii_case(name));
            if same && self.html.as_bytes().get(end).is_none_or(|&b| ends_name(b)) {
                self.tag(start);
                return;
            }
        }
        self.at = self.html.len();
    }

    fn marks(&self) -> Marks {
        let inline = || self.inline.iter().rev();
        Marks {
            bold: inline().find_map(|open| open.bold).unwrap_or(false),
            italic: inline().find_map(|open| open.italic).unwrap_or(false),
            link: self.link.clone(),
        }
    }

    /// Takes in text whose characters are decoded. Outside `pre`, spaces and
    /// line breaks in a row are one space, and none starts or ends a line.
    fn text(&mut self, text: &str) {
        if self.dropped.is_some() {
            return;
        }
        let first_break = if self.pre_starts { text.strip_prefix("\r\n").or(text.strip_prefix('\n')) } else { None };
        let text = first_break.unwrap_or(text);
        self.pre_starts = false;
        let mut kept = String::new();
        if self.pre > 0 {
            kept.push_str(text);
            self.space = false;
        } else {
            let mut starts = matches!(self.block.last(), None | Some('\n'));
            for c in text.chars() {
                let space = c.is_ascii() && is_space(c as u8);
                if !space {
                    kept.push(c);
                } else if !self.space && !starts {
                    kept.push(' ');
                }
                self.space = space && (self.space || !starts);
                starts &= space;
            }
        }
        self.push(&kept);
    }

    fn push(&mut self, text: &str) {
        let runs = self.block.runs().len();
        let run = Run::new(text, self.marks());
        self.characters += run.text().chars().count();
        self.pieces += run.text().matches('\n').count();
        self.block.push(run);
        if self.block.runs().len() > runs {
            self.characters += self.block.runs().last().map_or(0, Run::address_length);
        }
    }

    /// Takes the last character away again, and all that it counted.
    fn pop(&mut self) {
        let runs = self.block.runs().len();
        let address = self.block.runs().last().map_or(0, Run::address_length);
        self.pieces -= usize::from(self.block.last() == Some('\n'));
        self.block.pop();
        self.characters -= 1;
        if self.block.runs().len() < runs {
            self.characters -= address;
        }
    }

    fn drop_space(&mut self) {
        if self.space {
            self.pop();
            self.space = false;
        }
    }

    fn line_break(&mut self) {
        self.drop_space();
        self.push("\n");
    }

    /// Ends the block, if there is one, and starts the next.
    fn end_block(&mut self) {
        self.drop_space();
        let kind = match (self.lists.last(), self.heading) {
            (Some(list), _) => Kind::Item(*list),
            (None, Some(level)) => Kind::Heading(level),
            (None, None) => Kind::Paragraph,
        };
        let is_block = !self.block.is_empty();
        // The last break of a block only gives it its height.
        if self.block.last() == Some('\n') {
            self.pop();
        }
        let block = std::mem::replace(&mut self.block, Block::empty(kind));
        if is_block {
            self.pieces += 1 + block.runs().len();
            self.blocks.push(block);
        }
    }
}

/// How many bytes of `text`, which follows `<!--`, the comment takes.
fn comment(text: &str) -> usize {
    if text.starts_with('>') {
        return 1;
    }
    if text.starts_with("->") {
        return 2;
    }
    let mut at = 0;
    while let Some(found) = text[at..].find("--") {
        let end = at + found + 2;
        if text[end..].starts_with('>') {
            return end + 1;
        }
        if text[end..].starts_with("!>") {
            return end + 2;
        }
        at = end - 1;
    }
    text.len()
}

/// Whether a `style` says bold and italic, or not bold and not italic. Its
/// other declarations are not looked at.
fn weight_and_slant(style: &str) -> (Option<bool>, Option<bool>) {
    let (mut bold, mut italic) = (None, None);
    for (name, value) in style.split(';').filter_map(|declaration| declaration.split_once(':')) {
        let (name, value) = (name.trim(), value.split('!').next().unwrap_or("").trim().to_ascii_lowercase());
        if name.eq_ignore_ascii_case("font-weight") {
            bold = match &*value {
                "bold" | "bolder" => Some(true),
                "normal" | "lighter" => Some(false),
                number => number.parse::<u16>().ok().map(|weight| weight >= 600),
            };
        } else if name.eq_ignore_ascii_case("font-style") {
            italic = match &*value {
                "italic" | "oblique" => Some(true),
                "normal" => Some(false),
                _ => None,
            };
        }
    }
    (bold, italic)
}

/// `text` with its character references read once: what they give is never
/// read again. Unknown names stay as they are written.
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        match reference(rest) {
            Some((c, length)) => {
                out.push(c);
                rest = &rest[length..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// The character that the reference after a `&` stands for, and how many
/// bytes it takes.
fn reference(text: &str) -> Option<(char, usize)> {
    let Some(number) = text.strip_prefix('#') else {
        let length = text.bytes().take(MAX_NAME).position(|b| b == b';')?;
        return named(&text[..length]).map(|c| (c, length + 1));
    };
    let (digits, base) = match number.strip_prefix(['x', 'X']) {
        Some(digits) => (digits, 16),
        None => (number, 10),
    };
    let length = digits.bytes().position(|b| !(b as char).is_digit(base)).unwrap_or(digits.len());
    if length == 0 {
        return None;
    }
    let value = |code: u32, digit: char| code.saturating_mul(base).saturating_add(digit.to_digit(base).unwrap_or(0));
    let code = digits[..length].chars().fold(0, value);
    let taken = text.len() - digits.len() + length + usize::from(digits[length..].starts_with(';'));
    Some((numbered(code), taken))
}

/// The character with this number. As a browser does, 128 to 159 are read
/// as Windows has them, and what is no character is U+FFFD.
fn numbered(code: u32) -> char {
    const WINDOWS: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match code {
        0 => '\u{fffd}',
        128..=159 => WINDOWS[code as usize - 128],
        _ => char::from_u32(code).unwrap_or('\u{fffd}'),
    }
}

/// The character with this name, of the names that pasted text has.
fn named(name: &str) -> Option<char> {
    /// The names of U+00A0 to U+00FF, in order.
    const LATIN: [&str; 96] = [
        "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf", "laquo", "not",
        "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro", "para", "middot", "cedil", "sup1",
        "ordm", "raquo", "frac14", "frac12", "frac34", "iquest", "Agrave", "Aacute", "Acirc", "Atilde", "Auml",
        "Aring", "AElig", "Ccedil", "Egrave", "Eacute", "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH",
        "Ntilde", "Ograve", "Oacute", "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc",
        "Uuml", "Yacute", "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
        "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde", "ograve", "oacute",
        "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc", "uuml", "yacute", "thorn", "yuml",
    ];
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "sbquo" => '‚',
        "ldquo" => '“',
        "rdquo" => '”',
        "bdquo" => '„',
        "lsaquo" => '‹',
        "rsaquo" => '›',
        "bull" => '•',
        "hellip" => '…',
        "euro" => '€',
        "trade" => '™',
        "larr" => '←',
        "rarr" => '→',
        "minus" => '−',
        "ne" => '≠',
        "le" => '≤',
        "ge" => '≥',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "thinsp" => '\u{2009}',
        "zwnj" => '\u{200c}',
        "zwj" => '\u{200d}',
        "lrm" => '\u{200e}',
        "rlm" => '\u{200f}',
        _ => char::from_u32(0xa0 + LATIN.iter().position(|latin| *latin == name)? as u32)?,
    })
}
