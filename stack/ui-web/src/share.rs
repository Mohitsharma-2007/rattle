//! Hand a text or a link to another app through the system's share sheet,
//! over `script`. Issue #1460.
//!
//! Owns: the snippet that opens the sheet, and reading what became of it.
//! Never absorbs: the channel rules and running a snippet, which stay
//! `script`'s, or sharing files.
//!
//! The property it keeps, tested in `tests/share.rs`: what is shared is
//! written as JSON, so no text a caller passes adds code to the snippet.

use crate::js::Answer;
use crate::script::{ScriptError, run};
use json::{Value, encode};

/// What to share: at least one of the three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shared<'a> {
    pub title: Option<&'a str>,
    pub text: Option<&'a str>,
    /// An address, which may be relative to the page's.
    pub url: Option<&'a str>,
}

/// What became of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The person chose an app. Whether it was sent there, no browser says.
    Shared,
    /// The person closed the sheet, or it has no app to offer.
    Dismissed,
    /// The browser allows it only during a click or a key press, and the
    /// page's policy may forbid it.
    Refused,
    /// This browser has no share sheet: offer to copy the link instead.
    Unsupported,
    /// It could not be shared, with the browser's reason: nothing was given,
    /// or the address is not one of the web.
    Failed(String),
}

impl Outcome {
    /// Reads the detail of a custom event on the channel. `None` when it is
    /// not one that `share` sends.
    pub fn read(detail: &str) -> Option<Outcome> {
        match Answer::read(detail)? {
            Answer::Message(_) => None,
            Answer::Done(value) => match value.as_str()? {
                "shared" => Some(Outcome::Shared),
                "dismissed" => Some(Outcome::Dismissed),
                "refused" => Some(Outcome::Refused),
                "unsupported" => Some(Outcome::Unsupported),
                _ => None,
            },
            Answer::Failed(why) => Some(Outcome::Failed(why)),
        }
    }
}

/// The snippet `share` sends.
pub(crate) fn snippet(shared: &Shared<'_>) -> String {
    let parts = [("title", shared.title), ("text", shared.text), ("url", shared.url)];
    let parts = parts.iter().filter_map(|(name, part)| Some(((*name).to_owned(), Value::String((*part)?.to_owned()))));
    format!(
        "if (!navigator.share) return \"unsupported\";
const shared = {};
try {{
    await navigator.share(shared);
    return \"shared\";
}} catch (error) {{
    if (error.name === \"AbortError\") return \"dismissed\";
    if (error.name === \"NotAllowedError\") return \"refused\";
    throw error;
}}",
        encode(&Value::Object(parts.collect()))
    )
}

/// Opens the share sheet with `shared` once this event is handled; call it
/// from a click. The `Outcome` comes back on `channel`.
pub fn share(channel: &str, shared: &Shared<'_>) -> Result<(), ScriptError> {
    run(channel, &snippet(shared))
}
