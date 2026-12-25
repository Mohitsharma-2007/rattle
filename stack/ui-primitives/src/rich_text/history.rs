//! Undo and redo of a rich text.
//!
//! Owns: the steps, which edits are one step, and how much is kept. A step
//! holds the range that changed and only the side of it that is not in the
//! document: typed text costs nothing here until it is undone. Never
//! absorbs: making an edit.

use super::document::{Block, Document, Kind, Position, Run};
use super::Selection;
use std::collections::VecDeque;

/// The most steps that can be undone. After that each new one drops the
/// oldest.
pub const MAX_STEPS: usize = 100;

/// The most that all steps hold, in bytes: their text, the addresses of
/// links, and [`PIECE`] for each block and run. A step counts with both of
/// its sides, so undoing and redoing change nothing. The largest step there
/// can be, one full document in place of another, fits. Past it the oldest
/// steps go, and no edit is refused.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// What a block or a run counts besides its text.
pub(super) const PIECE: usize = 64;

/// The most characters typed, or deleted, that are one step.
const MAX_JOINED: usize = 40;

/// What `blocks` count towards [`MAX_BYTES`].
pub(super) fn bytes(blocks: &[Block]) -> usize {
    let address = |run: &Run| run.marks().link.as_ref().map_or(0, |link| link.address().len());
    let run = |run: &Run| PIECE + run.text().len() + address(run);
    blocks.iter().map(|block| PIECE + block.runs().iter().map(run).sum::<usize>()).sum()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// The text from `start` to `end`, and what to put there instead.
    Text { start: Position, end: Position, other: Vec<Block> },
    /// The kinds of the blocks from `first` on.
    Kinds { first: usize, other: Vec<Kind> },
}

impl Change {
    /// Puts the other side into the document, and keeps the one it had.
    fn swap(&mut self, document: &mut Document) {
        match self {
            Change::Text { start, end, other } => {
                (*other, *end) = document.swap(*start, *end, std::mem::take(other));
            }
            Change::Kinds { first, other } => *other = document.swap_kinds(*first, std::mem::take(other)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Step {
    pub(super) change: Change,
    pub(super) before: Selection,
    pub(super) after: Selection,
    /// What both sides count.
    pub(super) bytes: usize,
}

/// What an edit is, to know whether it goes on with the last step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Typed,
    DeletedBefore,
    DeletedAfter,
    /// Never one step with another edit.
    Other,
}

/// A step that the next edit may still go on with.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Open {
    act: Act,
    characters: usize,
    /// The character typed or deleted last was a space.
    space: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    bytes: usize,
    open: Option<Open>,
}

impl History {
    /// The next edit is a step of its own.
    pub(super) fn close(&mut self) {
        self.open = None;
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Takes in a step. `text` is what it typed or deleted, in the order
    /// the caret went.
    pub(super) fn record(&mut self, act: Act, step: Step, text: impl Iterator<Item = char>) {
        self.bytes -= self.redo.iter().map(|step| step.bytes).sum::<usize>();
        self.redo.clear();
        self.bytes += step.bytes;

        let (mut characters, mut first, mut last) = (0, false, false);
        if act != Act::Other {
            for c in text {
                last = c.is_whitespace();
                first = if characters == 0 { last } else { first };
                characters += 1;
            }
        }
        let open = self.open.take().filter(|open| {
            // A word ends with the spaces after it.
            let new_word = open.space && !first;
            open.act == act && !new_word && open.characters + characters <= MAX_JOINED
        });
        match (&open, self.undo.back_mut()) {
            (Some(_), Some(back)) => join(back, step, act),
            _ => self.undo.push_back(step),
        }
        if act != Act::Other {
            characters += open.map_or(0, |open| open.characters);
            self.open = Some(Open { act, characters, space: last });
        }
        while self.undo.len() > MAX_STEPS || self.bytes > MAX_BYTES {
            let Some(oldest) = self.undo.pop_front() else { break };
            self.bytes -= oldest.bytes;
        }
    }

    /// Undoes the last step; the selection to show, if there was one.
    pub(super) fn undo(&mut self, document: &mut Document) -> Option<Selection> {
        self.close();
        let mut step = self.undo.pop_back()?;
        step.change.swap(document);
        let before = step.before;
        self.redo.push(step);
        Some(before)
    }

    /// Makes the last undone step again.
    pub(super) fn redo(&mut self, document: &mut Document) -> Option<Selection> {
        self.close();
        let mut step = self.redo.pop()?;
        step.change.swap(document);
        let after = step.after;
        self.undo.push_back(step);
        Some(after)
    }

    /// The steps held, and the memory that their text really takes, which
    /// is never more than they count.
    #[cfg(test)]
    pub(super) fn held(&self) -> (usize, usize) {
        let (mut counted, mut held) = (0, 0);
        for step in self.undo.iter().chain(&self.redo) {
            let holds = match &step.change {
                Change::Text { other, .. } => super::document::held(other),
                Change::Kinds { other, .. } => std::mem::size_of::<Kind>() * other.capacity(),
            };
            assert!(holds <= step.bytes, "a step that counts {} bytes holds {holds}", step.bytes);
            (counted, held) = (counted + step.bytes, held + holds);
        }
        assert_eq!(counted, self.bytes, "the sum that is kept is the sum of the steps");
        (self.undo.len() + self.redo.len(), held)
    }
}

/// Makes `step` a part of `back`, which it follows at the same caret.
fn join(back: &mut Step, step: Step, act: Act) {
    back.after = step.after;
    back.bytes += step.bytes;
    let (Change::Text { start, end, other }, Change::Text { start: next_start, end: next_end, other: next }) =
        (&mut back.change, step.change)
    else {
        return;
    };
    match act {
        Act::DeletedBefore => {
            // What went last stood before what went first.
            let deleted = std::mem::replace(other, next);
            append(other, deleted);
            (*start, *end) = (next_start, next_end);
        }
        Act::DeletedAfter => append(other, next),
        Act::Typed | Act::Other => *end = next_end,
    }
}

/// Goes on with the text of `more` where `text` ends; both are one block.
fn append(text: &mut [Block], more: Vec<Block>) {
    if let Some(last) = text.last_mut() {
        last.extend(more.iter().flat_map(|block| block.runs()).cloned());
    }
}
