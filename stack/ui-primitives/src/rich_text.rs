//! A rich text editor without its surface: paragraphs, headings and lists
//! with bold, italic and links, a selection, the edits, undo and redo, and
//! pasted HTML read down to what the editor knows. The platform's part is
//! to show the view, to say what the user did, and to put the caret where
//! `selection` says.
//!
//! A step of undo is a typed word with the spaces after it, the letters
//! deleted in a row, one composition of an input method, or one other edit.
//! An edit that the document has no room for is refused. Undo refuses
//! nothing: past its limits the oldest steps go.
//!
//! Owns: [`RichText`], its edits and its view. The document is
//! `rich_text/document.rs`, undo `history.rs`, the reading of HTML
//! `html.rs`, and the check of links `link.rs`. Every edit goes through
//! `edit`, `set_kind` or a composition, which leave the document sound and
//! the selection inside it.

mod document;
mod history;
mod html;
mod link;

use document::fitting;
pub use document::{Block, Document, Kind, Level, List, Marks, Position, Refused, Run, MAX_CHARACTERS, MAX_PIECES};
pub use history::{MAX_BYTES, MAX_STEPS};
pub use html::MAX_HTML;
pub use link::{Link, MAX_ADDRESS};

use crate::part::Part;
use history::{bytes, Act, Change, History, Step, PIECE};
use ui::element::{BuildError, Element};

/// What is selected: from `anchor`, where it began, to `focus`, where the
/// caret is. The same place twice is a caret alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Position,
    pub focus: Position,
}

impl Selection {
    pub fn new(anchor: Position, focus: Position) -> Selection {
        Selection { anchor, focus }
    }

    pub fn caret(at: Position) -> Selection {
        Selection { anchor: at, focus: at }
    }

    pub fn is_caret(&self) -> bool {
        self.anchor == self.focus
    }

    pub fn start(&self) -> Position {
        self.anchor.min(self.focus)
    }

    pub fn end(&self) -> Position {
        self.anchor.max(self.focus)
    }
}

/// What a button turns on and off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
}

impl Mark {
    fn of(self, marks: &mut Marks) -> &mut bool {
        match self {
            Mark::Bold => &mut marks.bold,
            Mark::Italic => &mut marks.italic,
        }
    }
}

/// Text of an input method that isn't final. It is in the document from
/// `start` to `end`, and no step of undo yet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Draft {
    start: Position,
    end: Position,
    marks: Marks,
    before: Selection,
    /// What it took the place of, once there is a first text.
    replaced: Option<Vec<Block>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichText {
    document: Document,
    selection: Selection,
    history: History,
    draft: Option<Draft>,
    /// The marks for what is typed next, chosen with nothing selected.
    next_marks: Option<Marks>,
}

impl RichText {
    /// An editor of `document`, with the caret at the start.
    pub fn new(document: Document) -> RichText {
        RichText { document, ..RichText::default() }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// The user moved the caret or selected something. Places outside the
    /// document become the nearest inside. During a composition the caret
    /// is the input method's, and nothing changes.
    pub fn select(&mut self, selection: Selection) {
        let selection =
            Selection::new(self.document.nearest(selection.anchor), self.document.nearest(selection.focus));
        if self.draft.is_none() && selection != self.selection {
            self.selection = selection;
            self.next_marks = None;
            self.history.close();
        }
    }

    /// The kind of the block the caret is in.
    pub fn kind(&self) -> Kind {
        self.document.blocks()[self.selection.focus.block].kind()
    }

    /// The marks that typed text gets.
    pub fn marks(&self) -> Marks {
        self.next_marks.clone().unwrap_or_else(|| self.marks_at_selection())
    }

    fn marks_at_selection(&self) -> Marks {
        let (start, over) = (self.selection.start(), !self.selection.is_caret());
        self.document.blocks()[start.block].marks_at(start.offset, over)
    }

    /// Whether all selected text has `mark`, or with nothing selected,
    /// whether typed text gets it.
    pub fn is_on(&self, mark: Mark) -> bool {
        let selected = self.document.copy(self.selection.start(), self.selection.end());
        let mut runs = selected.iter().flat_map(|block| block.runs()).peekable();
        if runs.peek().is_none() {
            return *mark.of(&mut self.marks());
        }
        runs.all(|run| *mark.of(&mut run.marks().clone()))
    }

    /// The link the caret is in or beside.
    pub fn link(&self) -> Option<Link> {
        let at = self.selection.focus;
        self.document.blocks()[at.block].link_at(at.offset).map(|(_, _, link)| link)
    }

    /// Puts `with` in place of the text from `start` to `end` as one step,
    /// with the caret behind it.
    fn edit(&mut self, start: Position, end: Position, with: Vec<Block>, act: Act) -> Result<(), Refused> {
        self.edit_and_select(start, end, with, act, None)
    }

    /// `edit`, with `select` selected after it instead. An edit that
    /// changes nothing is no step.
    fn edit_and_select(
        &mut self,
        start: Position,
        end: Position,
        with: Vec<Block>,
        act: Act,
        select: Option<Selection>,
    ) -> Result<(), Refused> {
        let before = self.selection;
        let changes = self.document.copy(start, end) != with;
        let typed = if act == Act::Typed { with.clone() } else { Vec::new() };
        let added = bytes(&with);
        let (removed, new_end) = self.document.replace(start, end, with)?;
        self.selection = select.unwrap_or(Selection::caret(new_end));
        self.next_marks = None;
        if !changes {
            self.history.close();
            return Ok(());
        }
        // Deleted backwards, the last character went first.
        let text: Vec<char> = match act {
            Act::Typed => text(&typed).collect(),
            Act::DeletedBefore => text(&removed).rev().collect(),
            Act::DeletedAfter => text(&removed).collect(),
            Act::Other => Vec::new(),
        };
        let bytes = added + bytes(&removed);
        let change = Change::Text { start, end: new_end, other: removed };
        self.history.record(act, Step { change, before, after: self.selection, bytes }, text.into_iter());
        Ok(())
    }

    /// Types `text` over the selection. A line break in it stays inside the
    /// block (Shift+Enter); `split` ends the block.
    pub fn insert_text(&mut self, text: &str) -> Result<(), Refused> {
        self.finish_draft();
        let (start, end) = (self.selection.start(), self.selection.end());
        let typed = Block::new(self.document.blocks()[start.block].kind(), [Run::new(text, self.marks())]);
        if typed.is_empty() { Ok(()) } else { self.edit(start, end, vec![typed], Act::Typed) }
    }

    /// Enter: ends the block at the caret and starts another. After a
    /// heading comes a paragraph, and an empty item leaves the list.
    pub fn split(&mut self) -> Result<(), Refused> {
        self.finish_draft();
        let (start, end) = (self.selection.start(), self.selection.end());
        let blocks = self.document.blocks();
        let kind = blocks[start.block].kind();
        if self.selection.is_caret() && matches!(kind, Kind::Item(_)) && blocks[start.block].is_empty() {
            self.set_kind(Kind::Paragraph);
            return Ok(());
        }
        let at_end = end.offset == blocks[end.block].len();
        let next = if matches!(kind, Kind::Heading(_)) && at_end { Kind::Paragraph } else { kind };
        let marks = Marks { link: None, ..self.marks() };
        self.edit(start, end, vec![Block::empty(kind), Block::empty(next)], Act::Other)?;
        self.next_marks = at_end.then_some(marks);
        Ok(())
    }

    /// Deletes the text between two places, which the platform found: a
    /// word, or a character as its user sees it.
    pub fn delete_range(&mut self, from: Position, to: Position) {
        self.finish_draft();
        let (from, to) = (self.document.nearest(from), self.document.nearest(to));
        let (start, end) = (from.min(to), from.max(to));
        if start == end {
            return;
        }
        let caret = self.selection.is_caret() && start.block == end.block;
        let act = match self.selection.focus {
            focus if caret && focus == end => Act::DeletedBefore,
            focus if caret && focus == start => Act::DeletedAfter,
            _ => Act::Other,
        };
        // An empty first block is what goes, and the other keeps its kind.
        let blocks = self.document.blocks();
        let kept = if blocks[start.block].is_empty() { end.block } else { start.block };
        let nothing = vec![Block::empty(blocks[kept].kind())];
        // Less text always fits.
        let _ = self.edit(start, end, nothing, act);
    }

    /// Backspace: deletes the selection, or the character before the
    /// caret. At the start of a block, an item or a heading becomes a
    /// paragraph, and a paragraph joins the block before it.
    pub fn backspace(&mut self) {
        self.finish_draft();
        let at = self.selection.focus;
        if !self.selection.is_caret() {
            return self.delete_range(self.selection.start(), self.selection.end());
        }
        let block = &self.document.blocks()[at.block];
        if at.offset > 0 {
            let characters = cluster_before(block.before(at.offset));
            self.delete_range(Position::new(at.block, at.offset - characters), at);
        } else if block.kind() != Kind::Paragraph {
            self.set_kind(Kind::Paragraph);
        } else if at.block > 0 {
            self.delete_range(Position::new(at.block - 1, usize::MAX), at);
        }
    }

    /// Delete: deletes the selection, or the character after the caret. At
    /// the end of a block, the next one joins it.
    pub fn delete(&mut self) {
        self.finish_draft();
        let at = self.selection.focus;
        if !self.selection.is_caret() {
            return self.delete_range(self.selection.start(), self.selection.end());
        }
        let blocks = self.document.blocks();
        let characters = cluster_after(blocks[at.block].after(at.offset));
        if characters > 0 {
            self.delete_range(at, Position::new(at.block, at.offset + characters));
        } else if at.block + 1 < blocks.len() {
            self.delete_range(at, Position::new(at.block + 1, 0));
        }
    }

    /// Makes every block that the selection touches a `kind`.
    pub fn set_kind(&mut self, kind: Kind) {
        self.finish_draft();
        let (first, last) = (self.selection.start().block, self.selection.end().block);
        if self.document.blocks()[first..=last].iter().all(|block| block.kind() == kind) {
            return;
        }
        let count = last - first + 1;
        let change = Change::Kinds { first, other: self.document.swap_kinds(first, vec![kind; count]) };
        let step = Step { change, before: self.selection, after: self.selection, bytes: PIECE * count };
        self.history.record(Act::Other, step, std::iter::empty());
    }

    /// Turns `mark` on for the selected text, or off if all of it has it.
    /// With nothing selected, for what is typed next.
    pub fn toggle(&mut self, mark: Mark) -> Result<(), Refused> {
        self.finish_draft();
        let on = !self.is_on(mark);
        if self.selection.is_caret() {
            let mut marks = self.marks();
            *mark.of(&mut marks) = on;
            self.next_marks = Some(marks);
            self.history.close();
            return Ok(());
        }
        self.remark(self.selection.start(), self.selection.end(), |marks| *mark.of(marks) = on)
    }

    /// Makes the selected text a link, or with `None`, no link. With
    /// nothing selected, the whole link that the caret is in or beside.
    pub fn set_link(&mut self, link: Option<Link>) -> Result<(), Refused> {
        self.finish_draft();
        let (mut start, mut end) = (self.selection.start(), self.selection.end());
        if start == end {
            let Some((from, to, _)) = self.document.blocks()[start.block].link_at(start.offset) else {
                return Ok(());
            };
            (start.offset, end.offset) = (from, to);
        }
        self.remark(start, end, |marks| marks.link = link.clone())
    }

    /// Changes the marks of the text from `start` to `end`. The selection
    /// stays.
    fn remark(&mut self, start: Position, end: Position, change: impl Fn(&mut Marks)) -> Result<(), Refused> {
        let marked = self.document.copy(start, end).into_iter().map(|block| block.marked(&change)).collect();
        self.edit_and_select(start, end, marked, Act::Other, Some(self.selection))
    }

    /// Pastes the blocks, runs and links that HTML holds; everything else
    /// in it is dropped (`rich_text/html.rs`). HTML that holds no text
    /// changes nothing.
    pub fn paste_html(&mut self, html: &str) -> Result<(), Refused> {
        let blocks = fitting(html::read(html)?)?;
        self.finish_draft();
        self.paste(blocks)
    }

    /// Pastes plain text: each line is a block, an item if the caret is in
    /// a list.
    pub fn paste_text(&mut self, text: &str) -> Result<(), Refused> {
        // No text this long fits, even if it is line breaks of two characters
        // as far as those fit.
        if text.chars().nth(MAX_CHARACTERS + 2 * MAX_PIECES).is_some() {
            return Err(Refused::DocumentFull);
        }
        let run = Run::new(text, Marks::default());
        // Finishing a changed draft clears the pending marks. Check the
        // marks that would be used without committing the draft yet.
        let typed = if self.next_marks.is_some() && self.draft_changes() {
            self.marks_at_selection()
        } else {
            self.marks()
        };
        let line = |line: &str| Block::new(Kind::Paragraph, [Run::new(line, typed.clone())]);
        let text = run.text().strip_suffix('\n').unwrap_or(run.text());
        // Any further lines already exceed the piece limit.
        let lines = text.split('\n').take(MAX_PIECES + 1).map(line);
        let mut blocks = fitting(lines.collect())?;
        self.finish_draft();
        if run.text().is_empty() {
            return Ok(());
        }
        if let Kind::Item(list) = self.document.blocks()[self.selection.start().block].kind() {
            blocks.iter_mut().for_each(|block| block.kind = Kind::Item(list));
        }
        self.paste(blocks)
    }

    /// Puts `blocks` in place of the selection. The first goes on in the
    /// block that is there, which keeps its kind unless it is empty.
    fn paste(&mut self, mut blocks: Vec<Block>) -> Result<(), Refused> {
        let Some(first) = blocks.first_mut() else { return Ok(()) };
        let (start, end) = (self.selection.start(), self.selection.end());
        let there = self.document.blocks();
        let nothing_there = start.offset == 0 && end.offset == there[end.block].len();
        if !nothing_there || first.kind == Kind::Paragraph {
            first.kind = there[start.block].kind();
        }
        self.edit(start, end, blocks, Act::Other)
    }

    /// Ends the step of undo: what is typed next is another. For a pause,
    /// or when focus leaves.
    pub fn end_step(&mut self) {
        self.history.close();
    }

    pub fn can_undo(&self) -> bool {
        self.draft_changes() || self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        !self.draft_changes() && self.history.can_redo()
    }

    /// Whether the text composed so far would be a step.
    fn draft_changes(&self) -> bool {
        let replaced = self.draft.as_ref().and_then(|draft| Some((draft, draft.replaced.as_ref()?)));
        replaced.is_some_and(|(draft, replaced)| self.document.copy(draft.start, draft.end) != *replaced)
    }

    /// Takes the last step back. Text of an input method that isn't final
    /// becomes final first, and is that step.
    pub fn undo(&mut self) {
        self.finish_draft();
        if let Some(selection) = self.history.undo(&mut self.document) {
            self.selection = selection;
            self.next_marks = None;
        }
    }

    /// Makes the last step that was undone again.
    pub fn redo(&mut self) {
        self.finish_draft();
        if let Some(selection) = self.history.redo(&mut self.document) {
            self.selection = selection;
            self.next_marks = None;
        }
    }

    /// An input method starts to compose over the selection. Until its end,
    /// any other edit makes the text so far final, and what the input
    /// method still says of it is ignored.
    pub fn compose_start(&mut self) {
        self.finish_draft();
        let (start, end) = (self.selection.start(), self.selection.end());
        self.draft = Some(Draft { start, end, marks: self.marks(), before: self.selection, replaced: None });
    }

    /// The text composed so far, in place of the one before.
    pub fn compose(&mut self, text: &str) -> Result<(), Refused> {
        let Some(draft) = &mut self.draft else { return Ok(()) };
        let kind = self.document.blocks()[draft.start.block].kind();
        let text = Block::new(kind, [Run::new(text, draft.marks.clone())]);
        let (there, end) = self.document.replace(draft.start, draft.end, vec![text])?;
        draft.replaced.get_or_insert(there);
        draft.end = end;
        self.selection = Selection::caret(end);
        Ok(())
    }

    /// The composition is done, with `text`: one step of undo. With no
    /// text it was cancelled. If `text` is refused, what was composed before
    /// it stays, as the step.
    pub fn compose_end(&mut self, text: &str) -> Result<(), Refused> {
        if Run::new(text, Marks::default()).text().is_empty() {
            self.compose_cancel();
            return Ok(());
        }
        let done = self.compose(text);
        self.finish_draft();
        done
    }

    /// The composition was cancelled: everything is as before it, selected
    /// text too, and there is no step.
    pub fn compose_cancel(&mut self) {
        let Some(draft) = self.draft.take() else { return };
        if let Some(replaced) = draft.replaced {
            self.document.swap(draft.start, draft.end, replaced);
        }
        self.selection = draft.before;
    }

    /// Makes the text composed so far one step.
    fn finish_draft(&mut self) {
        let changes = self.draft_changes();
        let Some(draft) = self.draft.take() else { return };
        self.history.close();
        if let (true, Some(replaced)) = (changes, draft.replaced) {
            self.next_marks = None;
            let composed = self.document.copy(draft.start, draft.end);
            let bytes = bytes(&composed) + bytes(&replaced);
            let change = Change::Text { start: draft.start, end: draft.end, other: replaced };
            let step = Step { change, before: draft.before, after: self.selection, bytes };
            self.history.record(Act::Other, step, std::iter::empty());
        }
    }

    /// The text, named `label`. It is not `contenteditable`: the surface
    /// that listens to the platform's edits is not built yet, and without
    /// it a browser would change the page behind the document.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        let blocks = self.document.blocks();
        let mut parts = Vec::new();
        let mut at = 0;
        while at < blocks.len() {
            let kind = blocks[at].kind();
            let mut count = 1;
            parts.push(match kind {
                Kind::Paragraph => block_view("p", "paragraph", &blocks[at]),
                Kind::Heading(level) => block_view(&format!("h{}", level.get()), "heading", &blocks[at]),
                Kind::Item(list) => {
                    count = blocks[at..].iter().take_while(|block| block.kind() == kind).count();
                    let items = blocks[at..at + count].iter().map(|block| block_view("li", "item", block));
                    let tag = if list == List::Bulleted { "ul" } else { "ol" };
                    Part::new(tag, "list").children(items).build()
                }
            });
            at += count;
        }
        Part::new("div", "editor")
            .attr("role", "textbox")
            .attr("aria-multiline", "true")
            .attr("aria-label", label)
            .attr("tabindex", "0")
            .children(parts)
            .build()
    }

    /// The steps held for undo and redo, and the bytes in them.
    #[cfg(test)]
    pub(crate) fn held(&self) -> (usize, usize) {
        self.history.held()
    }
}

/// The characters of `blocks`, without their ends.
fn text(blocks: &[Block]) -> impl DoubleEndedIterator<Item = char> + '_ {
    blocks.iter().flat_map(|block| block.runs()).flat_map(|run| run.text().chars())
}

/// Whether `c` belongs to the character before it: marks that combine,
/// joiners, the parts of a Hangul syllable, skin tones and tags. The scripts
/// whose vowel signs need Unicode's tables are not here: a sign goes alone.
fn extends(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1160}'..='\u{11ff}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}')
        || matches!(c, '\u{200c}' | '\u{200d}' | '\u{20d0}'..='\u{20ff}' | '\u{fe00}'..='\u{fe0f}')
        || matches!(c, '\u{fe20}'..='\u{fe2f}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}')
        || matches!(c, '\u{e0100}'..='\u{e01ef}')
}

/// Whether a joiner before `c` makes one picture of the two.
fn is_picture(c: char) -> bool {
    matches!(c, '\u{2190}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')
}

/// A letter of a flag, which is two of them.
fn is_flag(c: char) -> bool {
    matches!(c, '\u{1f1e6}'..='\u{1f1ff}')
}

/// How many characters Backspace deletes, of those before the caret, the
/// nearest first.
fn cluster_before(before: impl Iterator<Item = char>) -> usize {
    let mut before = before.peekable();
    let mut count = 0;
    while let Some(c) = before.next() {
        count += 1;
        match before.peek() {
            // Flags are pairs from the first letter on, so an odd one is alone.
            Some(_) if is_flag(c) => return count + before.take_while(|&c| is_flag(c)).count() % 2,
            Some(&next) if extends(c) && !next.is_whitespace() => {}
            Some('\u{200d}') if is_picture(c) => {}
            _ => break,
        }
    }
    count
}

/// How many characters Delete deletes, of those after the caret.
fn cluster_after(after: impl Iterator<Item = char>) -> usize {
    let mut count = 0;
    let mut last = None;
    for c in after {
        let goes_on = match last {
            None => true,
            Some('\u{200d}') if is_picture(c) => true,
            Some(last) if is_flag(last) && is_flag(c) => count == 1,
            Some(last) => extends(c) && !char::is_whitespace(last),
        };
        if !goes_on {
            break;
        }
        last = Some(c);
        count += 1;
    }
    count
}

/// A block as `tag`. A browser gives a line that is empty no height, so one
/// at the end holds a break of its own.
fn block_view(tag: &str, part: &str, block: &Block) -> Result<Element, BuildError> {
    let runs = block.runs();
    let mut built = Part::new(tag, part);
    let mut at = 0;
    while at < runs.len() {
        let link = &runs[at].marks().link;
        let same = runs[at..].iter().take_while(|run| run.marks().link == *link).count();
        let inside = runs[at..at + same].iter().flat_map(run_view);
        built = match link {
            Some(link) => built.child(Part::new("a", "link").attr("href", link.address()).children(inside).build()),
            None => built.children(inside),
        };
        at += same;
    }
    if matches!(block.last(), None | Some('\n')) { built.child(line_break()).build() } else { built.build() }
}

fn run_view(run: &Run) -> Vec<Result<Element, BuildError>> {
    let mut parts = Vec::new();
    for (at, line) in run.text().split('\n').enumerate() {
        if at > 0 {
            parts.push(line_break());
        }
        if !line.is_empty() {
            parts.push(Ok(Element::text(line)));
        }
    }
    if run.marks().italic {
        parts = vec![Part::new("em", "italic").children(parts).build()];
    }
    if run.marks().bold {
        parts = vec![Part::new("strong", "bold").children(parts).build()];
    }
    parts
}

fn line_break() -> Result<Element, BuildError> {
    Part::new("br", "break").build()
}
