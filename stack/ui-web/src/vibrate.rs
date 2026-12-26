//! Let the device vibrate, over `script`. Issue #1460.
//!
//! Owns: the snippet that starts and stops it, and reading the answer.
//! Never absorbs: the channel rules and running a snippet, which stay
//! `script`'s, or when an app should vibrate.

use crate::js::Answer;
use crate::script::{ScriptError, run};

/// What the browser said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The browser took the pattern. A device with no motor, or one that is
    /// set to stay still, says so too, and nothing moves.
    Accepted,
    /// The browser refused: the person has not touched the page yet, or the
    /// page's policy forbids it.
    Refused,
    /// This browser cannot vibrate.
    Unsupported,
}

impl Outcome {
    /// Reads the detail of a custom event on the channel. `None` when it is
    /// not one that these snippets send.
    pub fn read(detail: &str) -> Option<Outcome> {
        let Answer::Done(value) = Answer::read(detail)? else { return None };
        match value.as_str()? {
            "accepted" => Some(Outcome::Accepted),
            "refused" => Some(Outcome::Refused),
            "unsupported" => Some(Outcome::Unsupported),
            _ => None,
        }
    }
}

/// The snippet `pattern` sends.
pub(crate) fn snippet(times: &[u16]) -> String {
    let times: Vec<String> = times.iter().map(u16::to_string).collect();
    format!(
        "if (!navigator.vibrate) return \"unsupported\";
return navigator.vibrate([{}]) ? \"accepted\" : \"refused\";",
        times.join(",")
    )
}

/// Vibrates once this event is handled: `times` are milliseconds, the first
/// moving, the second still, and so on. It takes the place of a pattern that
/// still runs. The `Outcome` comes back on `channel`.
pub fn pattern(channel: &str, times: &[u16]) -> Result<(), ScriptError> {
    run(channel, &snippet(times))
}

/// Stops it.
pub fn stop(channel: &str) -> Result<(), ScriptError> {
    pattern(channel, &[])
}
