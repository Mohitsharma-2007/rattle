//! A UTF-8 check that reads one byte at a time and says "no" at the first
//! byte that no valid text can have there (RFC 3629 section 4, and the
//! table in the Unicode standard, "Well-Formed UTF-8 Byte Sequences").
//!
//! `std::str::from_utf8` needs the whole text. A WebSocket text message
//! arrives in pieces, with a character split between two frames, and RFC 6455
//! section 8.1 wants the connection failed for bad UTF-8, so the check has to
//! keep its place between bytes.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Utf8 {
    /// Continuation bytes still to come for the character in progress.
    need: u8,
    /// The range the next byte must be in.
    low: u8,
    high: u8,
    /// Bytes taken of the character in progress: 0 between characters.
    held: u8,
}

impl Utf8 {
    pub(crate) fn new() -> Utf8 {
        Utf8 { need: 0, low: 0x80, high: 0xBF, held: 0 }
    }

    /// Takes the next byte; false if no valid text can have it here.
    pub(crate) fn push(&mut self, byte: u8) -> bool {
        if self.need > 0 {
            if byte < self.low || byte > self.high {
                return false;
            }
            self.need -= 1;
            self.held = if self.need == 0 { 0 } else { self.held + 1 };
            (self.low, self.high) = (0x80, 0xBF);
            return true;
        }
        // The first byte decides how many follow, and for four lead bytes
        // what the second may be: no overlong forms, no surrogates, no
        // code point above U+10FFFF.
        let (need, low, high) = match byte {
            0x00..=0x7F => return true,
            0xC2..=0xDF => (1, 0x80, 0xBF),
            0xE0 => (2, 0xA0, 0xBF),
            0xE1..=0xEC | 0xEE..=0xEF => (2, 0x80, 0xBF),
            0xED => (2, 0x80, 0x9F),
            0xF0 => (3, 0x90, 0xBF),
            0xF1..=0xF3 => (3, 0x80, 0xBF),
            0xF4 => (3, 0x80, 0x8F),
            _ => return false,
        };
        (self.need, self.low, self.high) = (need, low, high);
        self.held = 1;
        true
    }

    /// Whether the text so far ends between characters.
    pub(crate) fn at_boundary(&self) -> bool {
        self.need == 0
    }

    /// How many of the last bytes taken belong to a character that is not
    /// whole yet: 0 to 3. A text cut that many bytes before its end is
    /// valid UTF-8.
    pub(crate) fn pending(&self) -> usize {
        self.held as usize
    }
}
