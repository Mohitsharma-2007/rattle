//! Where the device is, over `script`: one position (`locate`), or each new
//! one (`watch`, until `stop`).
//!
//! Owns: the snippets that ask the browser, and reading their answers. Never
//! absorbs: the channel rules and running a snippet, which stay `script`'s,
//! or asking for permission, which the browser does itself on the first call.
//!
//! The property it keeps, tested in `tests/geo.rs`: a detail reads as a
//! position only if its latitude, longitude and accuracy are numbers in
//! range, so a component never computes with a made-up place.

use crate::js::Answer;
use crate::script::{ScriptError, post, run};
use json::{Value, encode};

/// How to measure. The default takes any accuracy, waits as long as it
/// needs and takes no saved position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Ask for the best the device can do, which can be slow and use power.
    pub high_accuracy: bool,
    /// Give up on a position after this long.
    pub timeout_ms: Option<u32>,
    /// Take a saved position up to this old.
    pub max_age_ms: u32,
}

/// A place on Earth (WGS 84), as the browser gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    /// Degrees north, -90 to 90.
    pub latitude: f64,
    /// Degrees east, -180 to 180.
    pub longitude: f64,
    /// The radius in metres that the true place is likely within.
    pub accuracy: f64,
    /// Metres above the ellipsoid.
    pub altitude: Option<f64>,
    /// Degrees clockwise from north; none while standing still.
    pub heading: Option<f64>,
    /// Metres per second.
    pub speed: Option<f64>,
    /// When it was measured, in milliseconds since 1970.
    pub at_ms: f64,
}

/// What came back on the channel.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    At(Position),
    /// The person, or the page's policy, said no. A watch ends here.
    Denied,
    /// The device or the browser cannot tell. A watch goes on.
    Unavailable,
    /// None within `timeout_ms`. A watch goes on.
    TimedOut,
    /// The watch ended, after `stop`.
    Stopped,
    /// The snippet itself failed, with its reason.
    Failed(String),
}

impl Update {
    /// Reads the detail of a custom event on the channel. `None` when it is
    /// not one that these snippets send.
    pub fn read(detail: &str) -> Option<Update> {
        match Answer::read(detail)? {
            Answer::Failed(why) => Some(Update::Failed(why)),
            Answer::Done(Value::Null) => Some(Update::Stopped),
            Answer::Message(value) | Answer::Done(value) => match value.get("code") {
                Some(code) => match code.as_f64()? {
                    1.0 => Some(Update::Denied),
                    2.0 => Some(Update::Unavailable),
                    3.0 => Some(Update::TimedOut),
                    _ => None,
                },
                None => position(&value).map(Update::At),
            },
        }
    }
}

fn position(value: &Value) -> Option<Position> {
    let number = |key: &str| value.get(key)?.as_f64().filter(|n| n.is_finite());
    let within = |key: &str, limit: f64| number(key).filter(|n| n.abs() <= limit);
    Some(Position {
        latitude: within("latitude", 90.0)?,
        longitude: within("longitude", 180.0)?,
        accuracy: number("accuracy").filter(|n| *n >= 0.0)?,
        altitude: number("altitude"),
        heading: number("heading"),
        speed: number("speed"),
        at_ms: number("at")?,
    })
}

/// What both snippets start with: `geo`, `options`, and `read`, since the
/// browser's position object has no fields that JSON would see.
fn setup(options: &Options) -> String {
    let mut fields = vec![
        ("enableHighAccuracy".to_owned(), Value::Bool(options.high_accuracy)),
        ("maximumAge".to_owned(), Value::Number(options.max_age_ms.into())),
    ];
    if let Some(limit) = options.timeout_ms {
        fields.push(("timeout".to_owned(), Value::Number(limit.into())));
    }
    format!(
        "const geo = globalThis.navigator?.geolocation;
if (!geo) return {{code: 2}};
const options = {};
const read = ({{coords: c, timestamp: at}}) => ({{latitude: c.latitude, longitude: c.longitude,
    accuracy: c.accuracy, altitude: c.altitude, heading: c.heading, speed: c.speed, at}});
",
        encode(&Value::Object(fields.into()))
    )
}

/// The snippet `locate` sends.
pub fn locate_snippet(options: &Options) -> String {
    setup(options)
        + "return await new Promise(done =>
    geo.getCurrentPosition(place => done(read(place)), error => done({code: error.code}), options));"
}

/// The snippet `watch` sends. When the app stops, or another snippet takes
/// the channel, it stops the device from measuring and says no more.
pub fn watch_snippet(options: &Options) -> String {
    setup(options)
        + "return await new Promise(done => {
    if (channel.signal.aborted) return;
    const id = geo.watchPosition(place => channel.send(read(place)), error => {
        if (error.code !== 1) return channel.send({code: error.code});
        geo.clearWatch(id);
        done({code: 1});
    }, options);
    channel.signal.addEventListener(\"abort\", () => geo.clearWatch(id));
    channel.onmessage = () => {
        geo.clearWatch(id);
        done(null);
    };
});"
}

/// Asks once where the device is. The browser may first ask the person. One
/// `Update` comes back on `channel`.
pub fn locate(channel: &str, options: &Options) -> Result<(), ScriptError> {
    run(channel, &locate_snippet(options))
}

/// Sends an `Update` on `channel` for each new position until `stop`, a
/// refusal, another snippet on the channel, or the end of the app.
pub fn watch(channel: &str, options: &Options) -> Result<(), ScriptError> {
    run(channel, &watch_snippet(options))
}

/// Ends the watch on `channel`, which answers `Stopped`.
pub fn stop(channel: &str) -> Result<(), ScriptError> {
    post(channel, Value::Null)
}
