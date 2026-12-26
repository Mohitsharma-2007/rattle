//! The typed data of every standard event besides the four with a frame
//! kind of their own (`DELIVERED`). `ui.js` sends the event's numbers and
//! flags, then its texts, each in the order the event's fields are read
//! here: how many numbers and how many texts as two u32 words, the numbers
//! as f64, then each text as its length in a word and its UTF-8. All of it
//! is little-endian, so no digits are parsed.
//!
//! Owns: reading those into `ui_state::events::Event`. Never absorbs: the
//! frame around them (`lib.rs`), or picking them off a native event
//! (`ui.js`). A value the frame leaves out is 0 or "".

use ui_state::events::Event;
use ui_state::events::data::*;
use ui_state::files::FileInfo;
use ui_state::transfer::{Effect, Transfer};

fn point(row: &[f64]) -> TouchPoint {
    TouchPoint { id: row[0] as i32, x: row[1], y: row[2], radius_x: row[3], radius_y: row[4], force: row[5] }
}

/// Files from three numbers (id, size, date) and two texts (name, type) each.
fn file_list(numbers: &[f64], texts: &[&str]) -> Vec<FileInfo> {
    let rows = numbers.chunks_exact(3).zip(texts.chunks_exact(2));
    rows.map(|(row, text)| FileInfo {
        id: row[0] as u64,
        name: text[0].to_owned(),
        size: row[1] as u64,
        mime: text[1].to_owned(),
        modified_ms: Some(row[2] as i64),
    })
    .collect()
}

/// What a frame holds: its numbers and its texts, each in the order sent.
struct Sent<'a> {
    numbers: Vec<f64>,
    texts: Vec<&'a str>,
    /// The first of each, with 0 and "" for what the frame leaves out.
    n: [f64; 9],
    t: [&'a str; 2],
}

impl<'a> Sent<'a> {
    /// `None` if the frame does not hold exactly what it says.
    fn read(mut input: &'a [u8]) -> Option<Sent<'a>> {
        let (count, texts) = (crate::word(&mut input)? as usize, crate::word(&mut input)?);
        let (bytes, mut input) = input.split_at_checked(count.checked_mul(8)?)?;
        let numbers = bytes.as_chunks::<8>().0.iter().map(|bytes| f64::from_le_bytes(*bytes)).collect();
        let mut sent = Sent { numbers, texts: Vec::new(), n: [0.0; 9], t: [""; 2] };
        for _ in 0..texts {
            let length = crate::word(&mut input)? as usize;
            let (bytes, rest) = input.split_at_checked(length)?;
            sent.texts.push(std::str::from_utf8(bytes).ok()?);
            input = rest;
        }
        sent.n.iter_mut().zip(&sent.numbers).for_each(|(field, number)| *field = *number);
        sent.t.iter_mut().zip(&sent.texts).for_each(|(field, text)| *field = *text);
        input.is_empty().then_some(sent)
    }

    /// The numbers from `i` on: the rows of a list.
    fn rows(&self, i: usize) -> &[f64] {
        self.numbers.get(i..).unwrap_or(&[])
    }

    /// The texts from `i` on.
    fn more(&self, i: usize) -> &[&'a str] {
        self.texts.get(i..).unwrap_or(&[])
    }

    /// Every event with modifiers has them as its first number.
    fn modifiers(&self) -> Modifiers {
        let bits = self.n[0] as u8;
        Modifiers { shift: bits & 1 != 0, ctrl: bits & 2 != 0, alt: bits & 4 != 0, meta: bits & 8 != 0 }
    }
}

/// What an event borrows and the frame does not hold as such. `read` owns
/// it, so it is freed in one place, whichever reader filled it.
#[derive(Default)]
struct Lists {
    touches: Vec<TouchPoint>,
    files: Vec<FileInfo>,
    transfer: Option<Transfer>,
}

/// Makes the event of kind `at` of its shape. `None` if the frame does not
/// fit it.
type Reader = for<'a> fn(usize, &'a Sent<'_>, &'a mut Lists) -> Option<Event<'a>>;

/// The events from the first after click, input and submit on, in the order
/// of `ui_state::events::names()`: how many share a shape, and its reader.
const SHAPES: [(usize, Reader); 14] = [
    (PointerKind::ALL.len(), pointer),
    (MouseKind::ALL.len(), mouse),
    (TouchKind::ALL.len(), touch),
    (1, wheel),
    (KeyKind::ALL.len(), key),
    (FocusKind::ALL.len(), focus),
    (ClipboardKind::ALL.len(), clipboard),
    (DragKind::ALL.len(), drag),
    (MediaKind::ALL.len(), media),
    (AnimationKind::ALL.len(), animation),
    (TransitionKind::ALL.len(), transition),
    (ScrollKind::ALL.len(), scroll),
    (SelectionKind::ALL.len(), selection),
    (FormKind::ALL.len(), form),
];

/// Reads event `at` of `ui_state::events::names()` and hands it to
/// `then`. `None` if there is none, if it has a frame kind of its own, or
/// if the frame does not hold exactly what it says.
pub(crate) fn read<R>(at: usize, input: &[u8], then: impl FnOnce(Event<'_>) -> R) -> Option<R> {
    let mut at = at.checked_sub(3)?; // click, input and submit
    for &(kinds, reader) in &SHAPES {
        if at < kinds {
            let sent = Sent::read(input)?;
            return reader(at, &sent, &mut Lists::default()).map(then);
        }
        at -= kinds;
    }
    None
}

fn pointer<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    let kind = match sent.t[0] {
        "touch" => PointerType::Touch,
        "pen" => PointerType::Pen,
        _ => PointerType::Mouse,
    };
    Some(Event::Pointer(*PointerKind::ALL.get(at)?, Pointer {
        id: sent.n[1] as i32,
        kind,
        primary: sent.n[2] != 0.0,
        x: sent.n[3],
        y: sent.n[4],
        buttons: sent.n[5] as u16,
        pressure: sent.n[6],
        width: sent.n[7],
        height: sent.n[8],
        modifiers: sent.modifiers(),
    }))
}

fn mouse<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    Some(Event::Mouse(*MouseKind::ALL.get(at)?, Mouse {
        x: sent.n[1],
        y: sent.n[2],
        button: sent.n[3] as i16,
        buttons: sent.n[4] as u16,
        modifiers: sent.modifiers(),
    }))
}

fn touch<'a>(at: usize, sent: &'a Sent<'_>, lists: &'a mut Lists) -> Option<Event<'a>> {
    lists.touches = sent.rows(2).chunks_exact(6).map(point).collect();
    let (touches, changed) = lists.touches.split_at_checked(sent.n[1] as usize)?;
    Some(Event::Touch(*TouchKind::ALL.get(at)?, Touch { touches, changed, modifiers: sent.modifiers() }))
}

fn wheel<'a>(_: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    let mode = match sent.n[4] as u8 {
        1 => WheelMode::Line,
        2 => WheelMode::Page,
        _ => WheelMode::Pixel,
    };
    Some(Event::Wheel(Wheel {
        dx: sent.n[1],
        dy: sent.n[2],
        dz: sent.n[3],
        mode,
        x: sent.n[5],
        y: sent.n[6],
        modifiers: sent.modifiers(),
    }))
}

fn key<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    let kind = *KeyKind::ALL.get(at)?;
    if kind == KeyKind::Down {
        return None; // It has a frame kind of its own.
    }
    let (repeat, composing) = (sent.n[1] != 0.0, sent.n[2] != 0.0);
    Some(Event::Key(kind, Key { key: sent.t[0], code: sent.t[1], repeat, composing, modifiers: sent.modifiers() }))
}

fn focus<'a>(at: usize, _: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    Some(Event::Focus(*FocusKind::ALL.get(at)?))
}

fn clipboard<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    Some(Event::Clipboard(*ClipboardKind::ALL.get(at)?, Clipboard { text: sent.texts.first().copied() }))
}

fn drag<'a>(at: usize, sent: &'a Sent<'_>, lists: &'a mut Lists) -> Option<Event<'a>> {
    let effects = sent.n[3] as u8;
    let mut allowed = Effect::ALL.to_vec();
    allowed.retain(|effect| effects >> *effect as u8 & 1 != 0);
    // The texts are the files' first, then each kind of data with its data.
    let dropped = file_list(sent.rows(4), &sent.texts);
    let data = sent.more(2 * dropped.len()).chunks_exact(2);
    let mut transfer = Transfer::new().allow(&allowed);
    for file in dropped {
        transfer = transfer.file(file);
    }
    for pair in data {
        transfer = transfer.with(pair[0], pair[1]);
    }
    let transfer = lists.transfer.insert(transfer);
    let (x, y) = (sent.n[1], sent.n[2]);
    Some(Event::Drag(*DragKind::ALL.get(at)?, Drag { x, y, transfer, modifiers: sent.modifiers() }))
}

fn media<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    Some(Event::Media(*MediaKind::ALL.get(at)?, Media {
        current_time: sent.n[0],
        duration: sent.n[1],
        volume: sent.n[2],
        rate: sent.n[3],
        muted: sent.n[4] != 0.0,
        paused: sent.n[5] != 0.0,
        ended: sent.n[6] != 0.0,
    }))
}

fn animation<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    let (name, elapsed, pseudo) = (sent.t[0], sent.n[0], sent.t[1]);
    Some(Event::Animation(*AnimationKind::ALL.get(at)?, Animation { name, elapsed, pseudo }))
}

fn transition<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    let (property, elapsed, pseudo) = (sent.t[0], sent.n[0], sent.t[1]);
    Some(Event::Transition(*TransitionKind::ALL.get(at)?, Transition { property, elapsed, pseudo }))
}

fn scroll<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    Some(Event::Scroll(*ScrollKind::ALL.get(at)?, ScrollPosition { top: sent.n[0], left: sent.n[1] }))
}

fn selection<'a>(at: usize, sent: &'a Sent<'_>, _: &'a mut Lists) -> Option<Event<'a>> {
    let (start, end) = (sent.n[0] as u32, sent.n[1] as u32);
    Some(Event::Selection(*SelectionKind::ALL.get(at)?, Selection { start, end, text: sent.t[0] }))
}

fn form<'a>(at: usize, sent: &'a Sent<'_>, lists: &'a mut Lists) -> Option<Event<'a>> {
    lists.files = file_list(&sent.numbers, sent.more(1));
    Some(Event::Form(*FormKind::ALL.get(at)?, Form { value: sent.t[0], files: &lists.files }))
}
