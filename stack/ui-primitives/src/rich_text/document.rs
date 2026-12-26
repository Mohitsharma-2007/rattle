//! The document of a rich text: blocks of text with marks.
//!
//! Owns: [`Document`] and its parts, and the one way to change its text
//! (`replace`). Always true of a document:
//! - it has at least one block, and no run is empty;
//! - two runs side by side differ in their marks;
//! - its text holds no control characters but the tab and `\n`, which is a
//!   line break inside a block;
//! - it is within [`MAX_CHARACTERS`] and [`MAX_PIECES`].
//!
//! Never absorbs: the selection, undo, or HTML.

use super::link::Link;

/// The most characters a document holds. The address of a link counts once
/// for each run that has it.
pub const MAX_CHARACTERS: usize = 1_000_000;

/// The most blocks, runs and line breaks inside blocks a document holds,
/// together. Each is an element of the page.
pub const MAX_PIECES: usize = 20_000;

/// Why an edit was refused. The text is as it was. An edit in the middle of
/// a composition makes the text composed so far final before it looks for
/// room, so that text stays when the edit is refused, as a step of undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The pasted HTML is longer than [`super::MAX_HTML`]. The plain text
    /// that came with it may still fit. A composition goes on.
    HtmlTooLong,
    /// The document would pass [`MAX_CHARACTERS`] or [`MAX_PIECES`]. If that
    /// is a paste that even an empty document has no room for, a composition
    /// goes on too.
    DocumentFull,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Bulleted,
    Numbered,
}

/// The level of a heading, 1 to 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level(u8);

impl Level {
    /// The level nearest to `level`.
    pub fn new(level: u8) -> Level {
        Level(level.clamp(1, 6))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// What a block is. Items side by side with the same `List` are one list;
/// there are no lists inside lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    Heading(Level),
    Item(List),
}

/// How a run of text looks and where it leads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub link: Option<Link>,
}

/// Text with the same marks from end to end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    text: String,
    marks: Marks,
}

impl Run {
    /// Every kind of line break in `text` becomes `\n`; other control
    /// characters but the tab are left out.
    pub fn new(text: &str, marks: Marks) -> Run {
        Run { text: clean(text), marks }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn marks(&self) -> &Marks {
        &self.marks
    }

    pub(super) fn address_length(&self) -> usize {
        self.marks.link.as_ref().map_or(0, |link| link.address().chars().count())
    }
}

fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut after_return = false;
    for c in text.chars() {
        match c {
            '\n' if after_return => {}
            '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => out.push('\n'),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
        after_return = c == '\r';
    }
    // What was left out isn't held.
    out.shrink_to_fit();
    out
}

/// A paragraph, a heading or an item of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub(super) kind: Kind,
    runs: Vec<Run>,
}

impl Block {
    pub fn new(kind: Kind, runs: impl IntoIterator<Item = Run>) -> Block {
        let mut block = Block::empty(kind);
        block.extend(runs);
        block
    }

    pub(super) fn empty(kind: Kind) -> Block {
        Block { kind, runs: Vec::new() }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// How many characters it holds.
    pub fn len(&self) -> usize {
        self.runs.iter().map(|run| run.text.chars().count()).sum()
    }

    /// Adds `run` at the end, to the last run if the marks are the same.
    pub(super) fn push(&mut self, run: Run) {
        match self.runs.last_mut() {
            _ if run.text.is_empty() => {}
            Some(last) if last.marks == run.marks => last.text.push_str(&run.text),
            _ => self.runs.push(run),
        }
    }

    pub(super) fn extend(&mut self, runs: impl IntoIterator<Item = Run>) {
        runs.into_iter().for_each(|run| self.push(run));
    }

    /// Takes the last character away.
    pub(super) fn pop(&mut self) {
        if let Some(last) = self.runs.last_mut() {
            last.text.pop();
            if last.text.is_empty() {
                self.runs.pop();
            }
        }
    }

    pub(super) fn last(&self) -> Option<char> {
        self.runs.last().and_then(|run| run.text.chars().next_back())
    }

    /// The same text with each run's marks changed.
    pub(super) fn marked(self, change: impl Fn(&mut Marks)) -> Block {
        let runs = self.runs.into_iter().map(|mut run| {
            change(&mut run.marks);
            run
        });
        Block::new(self.kind, runs)
    }

    /// The run that holds the character after `offset`, and the byte in it
    /// where that starts. At the end of the block, one past the last run.
    fn locate(&self, offset: usize) -> (usize, usize) {
        let mut left = offset;
        for (at, run) in self.runs.iter().enumerate() {
            match run.text.char_indices().nth(left) {
                Some((byte, _)) => return (at, byte),
                None => left -= run.text.chars().count(),
            }
        }
        (self.runs.len(), 0)
    }

    /// Cuts the block at `offset`: what follows is a block of the same kind.
    fn split_off(&mut self, offset: usize) -> Block {
        let (at, byte) = self.locate(offset);
        let mut after = self.runs.split_off(at);
        if byte > 0 {
            let text = after[0].text.split_off(byte);
            let before = Run { text: std::mem::replace(&mut after[0].text, text), marks: after[0].marks.clone() };
            self.runs.push(before);
        }
        Block { kind: self.kind, runs: after }
    }

    /// Gives back memory of which most is not used: a text that was cut
    /// still has the room for all of it. Not at each edit, since that would
    /// copy a long text for each letter.
    fn settle(&mut self) {
        for run in &mut self.runs {
            if run.text.capacity() > 2 * run.text.len() + 64 {
                run.text.shrink_to_fit();
            }
        }
        if self.runs.capacity() > 2 * self.runs.len() + 4 {
            self.runs.shrink_to_fit();
        }
    }

    /// A copy of the characters from `from` to `to`.
    fn copy(&self, from: usize, to: usize) -> Block {
        let mut copy = Block::empty(self.kind);
        let mut start = 0;
        for run in &self.runs {
            let end = start + run.text.chars().count();
            if from < end && to > start {
                let (skip, take) = (from.saturating_sub(start), to.min(end) - from.max(start));
                let text = run.text.chars().skip(skip).take(take).collect();
                copy.push(Run { text, marks: run.marks.clone() });
            }
            start = end;
        }
        copy
    }

    /// The characters before `offset`, the nearest first.
    pub(super) fn before(&self, offset: usize) -> impl Iterator<Item = char> + '_ {
        let (at, byte) = self.locate(offset);
        let near = self.runs.get(at).map_or("", |run| &run.text[..byte]);
        near.chars().rev().chain(self.runs[..at].iter().rev().flat_map(|run| run.text.chars().rev()))
    }

    /// The characters after `offset`.
    pub(super) fn after(&self, offset: usize) -> impl Iterator<Item = char> + '_ {
        let (at, byte) = self.locate(offset);
        let near = self.runs.get(at).map_or("", |run| &run.text[byte..]);
        near.chars().chain(self.runs.iter().skip(at + 1).flat_map(|run| run.text.chars()))
    }

    /// The marks of text typed at `offset`: those of the character before
    /// it, or at the start those of the first. Text typed `over` other text
    /// looks like the start of that. A link is only for what is typed
    /// inside it.
    pub(super) fn marks_at(&self, offset: usize, over: bool) -> Marks {
        let (at, byte) = self.locate(offset);
        let after = self.runs.get(at);
        let before = if byte > 0 { after } else { at.checked_sub(1).and_then(|at| self.runs.get(at)) };
        let link = |run: Option<&Run>| run.and_then(|run| run.marks.link.clone());
        let near = if over { after.or(before) } else { before.or(after) };
        let mut marks = near.map_or(Marks::default(), |run| run.marks.clone());
        if link(before) != link(after) {
            marks.link = None;
        }
        marks
    }

    /// The link that `offset` is in or beside, and where its text starts
    /// and ends.
    pub(super) fn link_at(&self, offset: usize) -> Option<(usize, usize, Link)> {
        let mut found: Option<(usize, usize, Link)> = None;
        let mut start = 0;
        for run in &self.runs {
            let end = start + run.text.chars().count();
            found = match (found, &run.marks.link) {
                (Some((from, _, link)), Some(next)) if link == *next => Some((from, end, link)),
                (Some(link), _) if link.1 >= offset => return Some(link),
                (_, link) => link.clone().map(|link| (start, end, link)),
            };
            // The link there may go on in the next run.
            if found.as_ref().map_or(start, |link| link.0) > offset {
                break;
            }
            start = end;
        }
        found.filter(|link| (link.0..=link.1).contains(&offset))
    }
}

/// A place between two characters: the block, and how many of its
/// characters come before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub block: usize,
    pub offset: usize,
}

impl Position {
    pub fn new(block: usize, offset: usize) -> Position {
        Position { block, offset }
    }
}

/// How much a document holds, against its limits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Size {
    characters: usize,
    breaks: usize,
    /// The characters of the addresses of links.
    addresses: usize,
    /// Blocks and runs.
    pieces: usize,
}

impl Size {
    /// The addresses and pieces of `blocks`, without a look at their text.
    fn of(blocks: &[Block]) -> Size {
        let runs = || blocks.iter().flat_map(|block| &block.runs);
        let addresses = runs().map(Run::address_length).sum();
        Size { addresses, pieces: blocks.len() + runs().count(), ..Size::default() }
    }

    /// All that `blocks` hold.
    fn whole(blocks: &[Block]) -> Size {
        Size { characters: characters(blocks), breaks: breaks(blocks), ..Size::of(blocks) }
    }

    fn fits(&self) -> bool {
        self.characters + self.addresses <= MAX_CHARACTERS && self.pieces + self.breaks <= MAX_PIECES
    }
}

fn characters(blocks: &[Block]) -> usize {
    blocks.iter().map(Block::len).sum()
}

/// The line breaks inside `blocks`.
fn breaks(blocks: &[Block]) -> usize {
    let runs = blocks.iter().flat_map(|block| &block.runs);
    runs.map(|run| run.text.matches('\n').count()).sum()
}

/// `blocks`, unless no document has room for them.
pub(super) fn fitting(blocks: Vec<Block>) -> Result<Vec<Block>, Refused> {
    if Size::whole(&blocks).fits() { Ok(blocks) } else { Err(Refused::DocumentFull) }
}

/// Gives back all memory that `blocks` don't use. For what leaves the
/// document: a step of undo holds it, and counts only what is in it.
fn compact(blocks: &mut Vec<Block>) {
    for block in blocks.iter_mut() {
        block.runs.iter_mut().for_each(|run| run.text.shrink_to_fit());
        block.runs.shrink_to_fit();
    }
    blocks.shrink_to_fit();
}

/// The memory that `blocks` take, with what is allocated and not used.
#[cfg(test)]
pub(super) fn held(blocks: &Vec<Block>) -> usize {
    let run = |run: &Run| run.text.capacity() + run.marks.link.as_ref().map_or(0, |link| link.address().len());
    let block = |block: &Block| {
        block.runs.capacity() * std::mem::size_of::<Run>() + block.runs.iter().map(run).sum::<usize>()
    };
    blocks.capacity() * std::mem::size_of::<Block>() + blocks.iter().map(block).sum::<usize>()
}

/// The text of a rich text, without a selection: what an app keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    blocks: Vec<Block>,
    size: Size,
}

impl Default for Document {
    /// One empty paragraph.
    fn default() -> Document {
        let blocks = vec![Block::empty(Kind::Paragraph)];
        Document { size: Size::of(&blocks), blocks }
    }
}

impl Document {
    /// A document of `blocks`; of none, one empty paragraph.
    pub fn new(blocks: Vec<Block>) -> Result<Document, Refused> {
        if blocks.is_empty() {
            return Ok(Document::default());
        }
        let size = Size::whole(&blocks);
        if size.fits() { Ok(Document { blocks, size }) } else { Err(Refused::DocumentFull) }
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        held(&self.blocks)
    }

    /// The place in the document nearest to `at`.
    pub(super) fn nearest(&self, at: Position) -> Position {
        let block = at.block.min(self.blocks.len() - 1);
        let length = self.blocks[block].len();
        Position::new(block, if at.block > block { length } else { at.offset.min(length) })
    }

    /// A copy of the text from `start` to `end`: a block for each that it
    /// touches, the first and last cut.
    pub(super) fn copy(&self, start: Position, end: Position) -> Vec<Block> {
        (start.block..=end.block)
            .map(|at| {
                let from = if at == start.block { start.offset } else { 0 };
                let to = if at == end.block { end.offset } else { usize::MAX };
                self.blocks[at].copy(from, to)
            })
            .collect()
    }

    /// Puts `with` in place of the text from `start` to `end`, and gives
    /// back what was there and where the new text ends. `with` has at least
    /// one block. Its first block goes on from the text before `start`, its
    /// last goes on with the text after `end`, and both keep the kinds of
    /// `with`. So the same call with what it gave back undoes it. What it
    /// gives back holds no memory besides its own text.
    pub(super) fn swap(&mut self, start: Position, end: Position, with: Vec<Block>) -> (Vec<Block>, Position) {
        let (length, last) = (with.len(), with.last().map_or(0, Block::len));
        let from = if length == 1 { start.offset } else { 0 };
        let new_end = Position::new(start.block + length - 1, from + last);

        let old = Size::of(&self.blocks[start.block..=end.block]);
        self.size.characters += characters(&with);
        self.size.breaks += breaks(&with);

        let after = self.blocks[end.block].split_off(end.offset);
        let mut removed = vec![self.blocks[start.block].split_off(start.offset)];
        let mut with = with.into_iter();
        if let Some(first) = with.next() {
            self.blocks[start.block].kind = first.kind;
            self.blocks[start.block].extend(first.runs);
        }
        removed.extend(self.blocks.splice(start.block + 1..end.block + 1, with));
        self.blocks[new_end.block].extend(after.runs);

        let new = Size::of(&self.blocks[start.block..=new_end.block]);
        self.size.characters -= characters(&removed);
        self.size.breaks -= breaks(&removed);
        self.size.addresses = self.size.addresses + new.addresses - old.addresses;
        self.size.pieces = self.size.pieces + new.pieces - old.pieces;

        self.blocks[start.block..=new_end.block].iter_mut().for_each(Block::settle);
        compact(&mut removed);
        (removed, new_end)
    }

    /// `swap`, unless the document would pass its limits.
    pub(super) fn replace(
        &mut self,
        start: Position,
        end: Position,
        with: Vec<Block>,
    ) -> Result<(Vec<Block>, Position), Refused> {
        let (removed, new_end) = self.swap(start, end, with);
        if self.size.fits() {
            return Ok((removed, new_end));
        }
        self.swap(start, new_end, removed);
        Err(Refused::DocumentFull)
    }

    /// Gives the blocks from `first` on these kinds, and gives back theirs.
    pub(super) fn swap_kinds(&mut self, first: usize, kinds: Vec<Kind>) -> Vec<Kind> {
        let blocks = self.blocks[first..].iter_mut();
        blocks.zip(kinds).map(|(block, kind)| std::mem::replace(&mut block.kind, kind)).collect()
    }
}
