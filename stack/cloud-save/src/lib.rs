// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `cloud_save`: an app's saves, kept for each signed-in person, so that they
//! follow the person from one device to the next. See issue #1434.
//!
//! Owns: `Saves`, the interface an app is written against (list, load, save
//! and delete a slot), whatever service keeps the saves; `folder`, the saves of
//! your own server, in files; `routes`, which serves them to signed-in people;
//! `remote`, the app's side of those routes. `folder::Own` and
//! `remote::Remote` both are `Saves`.
//! Never absorbs: who is signed in (`routes` is given a function that says it),
//! the meaning of a save (it is bytes), and choosing between two saves, which
//! only the app or the person can do.
//!
//! **Nothing is lost in silence.** Each save says which versions its device had
//! `seen` (loaded). It takes the place of those and of no other. When another
//! device saved in the meantime, that version stays beside the new one, and
//! both devices get both of them from `load`: the app shows them or joins them,
//! and saves the result with both as `seen`. `delete` works the same way: it
//! removes what the device had seen.
//!
//! The properties it keeps, tested in `tests.rs`: two devices that saved at
//! once both find both versions; a save that is sent again, because the answer
//! was lost, is the same version and no conflict; an upload that is cut short
//! or changed on the way leaves the earlier save as it was; a person reaches
//! only their own saves, whatever slot or version they ask for; one save, the
//! slots of a person and the versions of a slot each have a limit; a file that
//! was damaged on the disk is told and never overwritten.
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

pub mod folder;
pub mod remote;
pub mod routes;
mod wire;

pub use folder::{Folder, Limits, Own};
pub use remote::Remote;
pub use routes::{by_session, routes};

use crypto::sha256;
use std::fmt;

/// The most bytes in one save: what `server` reads as a body. `Limits` may set
/// less, never more.
pub const MAX_BYTES: usize = server::MAX_BODY;
/// The most versions of a slot that wait for a choice.
pub const MAX_VERSIONS: usize = 8;
/// The longest name of a slot.
pub const MAX_SLOT_NAME: usize = 64;

/// The saves of one signed-in person. The calls wait for the disk or the
/// network, so call them away from the thread that draws.
pub trait Saves: Send + Sync {
    /// Every slot that holds something, by name.
    fn list(&self) -> Result<Vec<Slot>, Error>;

    /// Every version of `slot`, in the order they were saved: none when nothing
    /// is saved there, one as a rule, more when devices saved at once.
    fn load(&self, slot: &str) -> Result<Vec<Version>, Error>;

    /// Saves `bytes` in `slot`. `seen` is the versions that this device has
    /// taken into `bytes`: what it loaded, or its own last save. They are
    /// replaced; a version that is not in `seen` is kept beside the new one.
    /// After `Error::Unavailable` the save may or may not have been made: the
    /// same call again is safe.
    fn save(&self, slot: &str, bytes: &[u8], seen: &[Id]) -> Result<Saved, Error>;

    /// Removes the versions in `seen` from `slot`, and gives what is left: a
    /// version that this device has not seen stays.
    fn delete(&self, slot: &str, seen: &[Id]) -> Result<Vec<Info>, Error>;
}

/// The name of one version of a slot, as the service gives it. Text of 1 to 128
/// letters, digits, `-`, `_` and `.`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(String);

impl Id {
    pub fn parse(text: &str) -> Option<Id> {
        let fits = (1..=128).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        fits.then(|| Id(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A version of a slot, without its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub id: Id,
    /// How many bytes.
    pub size: u64,
    /// When the service took it, in seconds since 1970, by the clock of the service.
    pub saved: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub info: Info,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub name: String,
    /// In the order they were saved. Empty when the slot is damaged: `load` says so.
    pub versions: Vec<Info>,
}

/// What a slot holds after a save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    /// The version that was saved: `seen` for this device's next save.
    pub id: Id,
    /// Every version that the slot holds now.
    pub versions: Vec<Info>,
}

impl Saved {
    /// Another device saved something that this one has not seen: `load`, let
    /// the person choose or join the versions, and save with all of them as `seen`.
    pub fn conflict(&self) -> bool {
        self.versions.iter().any(|version| version.id != self.id)
    }
}

/// Why a call was refused. Nothing was changed, except as `Unavailable` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nobody is signed in, or the sign-in has ended.
    NotSignedIn,
    /// A slot's name is 1 to 64 lowercase letters, digits, `-` and `_`.
    BadName,
    /// The save is larger than `max` bytes.
    TooLarge { max: u64 },
    /// The person has `max` slots already.
    TooManySlots { max: u64 },
    /// `MAX_VERSIONS` versions of this slot wait for a choice, or `seen` names more than that.
    TooManyVersions,
    /// What was kept for this slot no longer reads as it was written. It is left as it is.
    Damaged,
    /// The service or its disk could not be reached or failed; the text is for a log.
    Unavailable(String),
    /// The service said something else than this crate understands; the text is for a log.
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotSignedIn => f.write_str("nobody is signed in"),
            Error::BadName => f.write_str("a slot's name is 1 to 64 lowercase letters, digits, - and _"),
            Error::TooLarge { max } => write!(f, "a save has at most {max} bytes"),
            Error::TooManySlots { max } => write!(f, "a person has at most {max} slots"),
            Error::TooManyVersions => write!(f, "{MAX_VERSIONS} versions of this slot wait for a choice"),
            Error::Damaged => f.write_str("what was kept for this slot is damaged"),
            Error::Unavailable(why) => write!(f, "the saves could not be reached: {why}"),
            Error::Refused(why) => write!(f, "the service refused: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// Lowercase only: some file systems take `Main` and `main` for one name.
fn check_slot(name: &str) -> Result<(), Error> {
    let fits = (1..=MAX_SLOT_NAME).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if fits { Ok(()) } else { Err(Error::BadName) }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The id that our own server gives to `bytes` saved over `seen`. It is made
/// from them alone, so a save that is sent again has the same id.
fn id_of(bytes: &[u8], seen: &[Id]) -> Id {
    let mut seen: Vec<&str> = seen.iter().map(Id::as_str).collect();
    seen.sort_unstable();
    seen.dedup();
    let mut text = hex(&sha256(bytes));
    for id in seen {
        text.push(' ');
        text.push_str(id);
    }
    Id(hex(&sha256(text.as_bytes())))
}

#[cfg(test)]
mod tests;
