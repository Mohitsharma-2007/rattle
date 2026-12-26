//! The page's animation frames, for `ui_state::motion`. Issue #1467.
//!
//! Owns: starting and stopping them on a channel, and reading one from the
//! detail it arrives in. Never absorbs: what moves, which is the app's, or
//! the channel rules, which stay `script`'s.
//!
//! Each frame arrives before the browser draws it, so what the app shows for
//! it is on the screen in that same frame. Each one also says whether the
//! person asks for less motion, so a change of that setting counts at once.

use crate::js::Answer;
use crate::script::{ScriptError, post, run};
use json::Value;
use ui_state::motion::Frame;

/// Sends a frame before each time the browser draws, until `onmessage` or the
/// end of the channel. The handlers come after the request, as a waiting
/// message ends it from within `onmessage`, and the next request before the
/// frame, as the app may stop it from within `send`.
const SNIPPET: &str = "if (channel.signal.aborted) return;
const less = matchMedia(\"(prefers-reduced-motion: reduce)\");
await new Promise(done => {
  let last, id;
  const draw = now => {
    id = requestAnimationFrame(draw);
    const ms = now - (last ?? now);
    last = now;
    channel.send({ms, reduced: less.matches});
  };
  const end = () => { cancelAnimationFrame(id); done(); };
  id = requestAnimationFrame(draw);
  channel.signal.onabort = end;
  channel.onmessage = end;
});";

/// Starts the frames, once this event is handled. Each arrives on `channel`,
/// and `read` reads it. A second start on a channel begins again at 0 ms.
pub fn start(channel: &str) -> Result<(), ScriptError> {
    run(channel, SNIPPET)
}

/// Ends the frames on `channel`, once this event is handled. A page draws on
/// for as long as they run, so stop them when nothing moves.
pub fn stop(channel: &str) -> Result<(), ScriptError> {
    post(channel, Value::Null)
}

/// Reads the detail of a custom event on the channel. `None` when it is no
/// frame, as for the answer that says that they have ended.
pub fn read(detail: &str) -> Option<Frame> {
    let Answer::Message(value) = Answer::read(detail)? else { return None };
    let Value::Bool(reduced) = value.get("reduced")? else { return None };
    Some(Frame { ms: value.get("ms")?.as_f64()?, reduced: *reduced })
}
