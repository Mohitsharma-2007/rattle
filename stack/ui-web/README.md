# ui-web

The browser renderer from [RFC 0058](../../rfcs/0058-front-end.md).
The [counter](examples/counter.rs) is an ordinary [ui-state app](../ui-state/README.md).
The same Rust code that builds the native tests runs in the browser through
rustc's `wasm32-unknown-unknown` target. Rattle's own verified Wasm target
is separate work.

## Run the counter

With Python 3, rustc and its `wasm32-unknown-unknown` standard library installed,
build into an empty directory and serve that directory on loopback.

```sh
out=$(mktemp -d)
python3 -B stack/ui-web/build.py "$out"
python3 -u -m http.server --bind 127.0.0.1 --directory "$out" 0
```

Open the URL printed by the server. Click the label or the button. Each click
changes one text node. The [page](examples/index.html) passes the Wasm instance's
exports to `mount(host, exports)`. Call its return value to remove the listeners,
drop the app and clear the host. Each mount owns its host's children and one
Wasm instance. A nested app temporarily owns the children of its host.
If an outer update needs those children, it stops the nested app and
restores the original nodes first. Removing a branch stops its apps too.

## Run the controlled form

```sh
out=$(mktemp -d)
python3 -B stack/ui-web/build.py "$out" profile
python3 -u -m http.server --bind 127.0.0.1 --directory "$out" 0
```

Open the printed URL and try saving with an empty name. Choose Team to
see a rule that also depends on the alerts checkbox. Saving displays the
submitted values locally. Reset restores the initial signal values.

[`Form`](../ui-state/README.md#controlled-forms) marks its controls with
`data-ui-field`. The host sends a checkbox's live checked state as
`"true"` or `"false"` in an input event. A radio sends its selected value.
An unchanged signal can refuse an edit even when there are no patches.
The host reconciles the live field with its rendered default, skips
matching values to keep the caret, and lets the IME finish composing
before replacing a draft. Ordinary inputs keep their existing behavior.

## Where the work happens

- The app exports `ui_start` and calls `ui_web::start::<MyApp>(initial_state)`.
  The [Rust side](src/lib.rs) sends the initial tree as JSON. Text is a string.
  An element is `[tag, attributes, children]`. Keys stay in the runtime.
- The [host](src/ui.js) delivers every event in `ui_state::events::names()`
  that an element listens for, and `unsupported()` is empty.
  The first two little-endian u32 words give the event kind and the number
  of child indices. Each index is a u32. Kinds 0 to 3 are click, input,
  submit and keydown (`DELIVERED`).
  A click adds two signed 32-bit coordinates. Input and keydown append
  the value or key as UTF-8. Submit adds nothing. Kind 4 is a
  [custom event](#custom-elements-and-web-components). From 5 (`TYPED`) on,
  the kind is 5 plus the event's place in `names()`, and its
  [data](src/typed.rs) follows: a count of numbers and one of texts, the
  numbers as f64, then each text after its length. Kind 65,536 (`CONTACT`)
  is one finger going down, moving or lifting, with its time. The host sends
  it from the first touch on an element with a gesture listener to the last
  finger lifted; Rust answers with the patches of the
  [gesture](../ui-state/README.md#touch-gestures) it made, if any. Give an
  element that hears `swipe` or `pinch` the style `touch-action: none` (or
  `pan-y` to keep scrolling), or the browser takes the touch for a scroll or
  a zoom and no gesture comes. A tap is still followed by the browser's
  `click`. Kind 131,072 (`TICK`), with no path and no data, runs the app's
  [timers](../ui-state/README.md#timers) that are due. `Runtime::event_at`
  bubbles the event through the tree. The host honors stop and
  prevent-default flags before applying the returned patches. Input
  from a custom element during a patch could target the wrong row.
  The host ignores events fired synchronously by DOM changes in that
  frame. Send an event after the frame instead, e.g. via `queueMicrotask`.
- `ui_bytes(n)` provides a Rust-owned buffer for exactly n bytes until the
  next Wasm call. The host writes the event there and `ui_event()` returns
  the length of the JSON response. A malformed event gives a zero length.
  A runaway dispatch gives a null patch list. Both errors unmount the app.
- The host calls `ui_clock(performance.now())` before `ui_start()` and each
  `ui_event()`. When a timer is running, the sixth item of the response is the
  number of milliseconds until the next one is due, and the host sends a tick
  then. After the last timer is gone it is null once, and the host sleeps.
- Each patch starts with an operation and a path of child indices, counting
  text nodes. Moves reuse the existing DOM node. Attribute changes remove
  stale attributes and write only changed values. On an input, an explicit
  change to the `value` attribute also updates the live value, subject to
  native validation. Use `value=""` to clear a draft. An unchanged or
  omitted value leaves edits alone. File selection stays with the browser.

The browser, Wasm host and DOM calls are trusted. The app controls the tag
names, attribute names and URL or script contexts. The host creates text nodes
directly. It does not sanitize arbitrary markup or attributes. These are tests,
not proofs.

## Tests

```sh
stack/test.sh ui-web
python3 -B stack/controls.py ui-web
python3 -B stack/ui-web/test.py
python3 -B stack/ui-web/test_lazy.py
python3 -B stack/ui-web/test_islands.py
python3 -B stack/ui-web/test_work.py
python3 -B stack/ui-web/test_motion.py
python3 -B stack/ui-web/test_print.py
python3 -B stack/ui-web/test_theme.py
```

The [native tests](src/tests.rs) check both frame shapes, dispatch and teardown.
The last command also needs Chrome or Chromium. Set `CHROME` to its executable
if needed. The [browser tests](tests.js) run the compiled counter, check its DOM
writes and exercise all six patch kinds, including focus across keyed moves. An SVG
chart built from a frame must match the same chart parsed from the server's
markup: each node in the SVG or HTML namespace, `xlink:href` in its own,
camelCase attributes in effect, and a bar's height updated in place. HTML
in an SVG `title` or `desc` is HTML, and `xml:lang` on an HTML node is a
plain name, as the parser has them.
The size check requires the sum of the separately gzipped HTML, JS and Wasm
files of the counter to stay below 50,000 bytes. An app that sends out no
value of its own (`emit`, `script::post`) carries no floating-point formatting. The dial runs as `<rattle-dial>` from plain HTML: an attribute and an `<x-dial>` event reach it, its `value-change` leaves it, a move keeps it and a removal stops it. [The scripts example](examples/scripts.rs) gets a snippet's value, three messages, a reply and a thrown error back. [The interop example](examples/interop.rs) fetches a `data:` URL, hears a page timer call back three times, and calls `Math.max`. [The every example](examples/every.rs) listens for all 83 standard events on a field and its form, and prints each with its data. [The gestures example](examples/gestures.rs) is touched by one finger, two and a pen, all sent by the test's own script. [The later example](examples/later.rs) counts clicks while its handler awaits a promise and a fetch, shows a rejection, and a second app hears nothing of the first one's late answer. [The stopwatch example](examples/stopwatch.rs) ticks by itself, and once it is stopped nothing wakes the app. No server or package install is needed for
the test.

## Custom elements and web components

Markup can use any custom element, with its own attributes, and listen to
its own events: `data-on-dial-change="turn"` on an `<x-dial>` delivers that
element's `dial-change` event as `Event::Custom { name, detail }`, with
`detail` as JSON (`null` if JSON cannot carry it). Every listener name that is not
a standard event's arrives this way, on frame kind 4 (`CUSTOM`), and so does
a `CustomEvent` that has a standard name, such as a component's own
`change`; the four in `DELIVERED` are always the standard event. The
host listens while the event captures, so an event that does not bubble
still reaches the app. Event names are lowercase letters, digits and `-`.

A handler sends events out with `ui_web::emit::emit(name, detail)`. They
leave after the event's patches, to `mount`'s `emit(name, detail)` option.

[`element.js`](element.js) exports an app as a custom element that plain
HTML can use. [The dial](examples/dial.rs) is one:

```js
import {define} from "./element.js";
const module = await WebAssembly.compileStreaming(fetch("./dial.wasm"));
define("rattle-dial", () => new WebAssembly.Instance(module).exports, {attributes: ["value"]});
```

```html
<rattle-dial value="3"></rattle-dial>
<script>document.querySelector("rattle-dial").addEventListener("value-change", e => console.log(e.detail.value));</script>
```

| The element | Why |
|---|---|
| Runs its own Wasm instance in an open shadow root | The page's styles and other apps cannot reach inside by accident |
| Sends an observed attribute as `ui-attribute` to the app's root element, detail `{name, value}` | The app decides what an attribute means; `value` is `null` once removed |
| Dispatches `ui-error` with the thrown error in `detail` when loading fails, and tries again on a later connect | A page waiting for `ui-ready` hears why the app stayed empty |
| Dispatches each emitted event from itself, bubbling and composed | A page or another app listens as it would to any element |
| Keeps its app when moved, stops it when removed | A move is a disconnect and a connect in one task |

## The user's languages

`ui_web::languages()` gives the browser's list, `navigator.languages`, with
the best first. The host hands it over before `ui_start` or `ui_hydrate`, so
the first frame can already be in the right language:

```rust
let mut messages = Translations::new(catalog, "en");
messages.choose_locale(languages().iter().map(String::as_str));
```

When the user changes the list while the app runs, its root element gets a
`languagechange` event: listen with `data-on-languagechange` and choose again.
[The languages example](examples/languages.rs) does both. A page that starts
from server HTML should keep the locale the server chose, in its snapshot,
so that both render the same text. The list is empty outside a browser.

## Follow the window's size, dark mode and less motion

`ui_web::environment()` gives the window's size in CSS pixels, its color
scheme and whether the user asked for less motion, and `ui_web::report`
passes them to a `ui_state::window::Window`
([`ui-state`](../ui-state/README.md)), which wakes only the readers of what
changed:

```rust
fn first() -> State {
    let mut window = Window::new(Size { width: 0.0, height: 0.0 });
    ui_web::report(&mut window); // the first frame is already right
    let dark = window.watch(Query::all([Condition::ColorScheme(ColorScheme::Dark)]));
    window.read_query(dark, 1);
    State { window, dark }
}
// in `view`, on the app's root element: data-on-window-change="changed"
// in `on_event`:
"changed" => ui_web::report(&mut state.window),
```

The host hands the size, color scheme and motion preference over before
`ui_start` or `ui_hydrate`, so the first frame already follows them. When the
window resizes or either media query changes while the app runs, its root
element gets a `window-change` event: listen with `data-on-window-change`,
report again and read again each query whose reader woke. A woken reader is
not subscribed until it reads again. `environment()` is `None` outside a
browser and on a page that sent nothing valid. [The theme example](examples/theme.rs)
follows all three. `test_theme.py` checks in Chrome or Chromium that dark and
light, less motion and resizing change the app and its styles while it runs.

## Run JavaScript and talk to it

A handler runs a snippet of JavaScript with
`ui_web::script::run(channel, code)`. After the event's patches and emitted
events, `ui.js` runs `code` as the body of an async function whose one
argument is `channel`. The snippet answers to the app's root element, which
listens with `data-on-<channel>`; each answer arrives as
`Event::Custom { name: channel, detail }`:

| The snippet | Arrives as `detail` |
|---|---|
| Calls `channel.send(value)`, any number of times | `{"message": value}` |
| Returns, or resolves to, `value` | `{"result": value}`, its last answer |
| Throws or rejects | `{"error": "the message"}` |

Until the snippet ends, a handler can answer it with
`ui_web::script::post(channel, value)`, which calls `channel.onmessage(value)`.
Posts wait until the snippet sets `onmessage`, as with a message port. A new
run on a channel takes it over, so later posts reach only the new snippet.
`channel.signal`, an `AbortSignal`, then aborts for the old one, as it does
when the app stops: a snippet that holds on to something lets go of it there.
[The scripts example](examples/scripts.rs) returns `6 * 7`, and counts to
three, replies, then returns the reply.

A channel is named as an emitted event is, and cannot be `click`, `input`,
`submit` or `keydown`. Outside an event that `ui-web` delivered (a server
render, `ui-live`, a test of the runtime alone), nothing runs JavaScript, so
`run` and `post` return `ScriptError::NoPage` rather than queue a script
that never runs. A page whose Content Security Policy forbids
`unsafe-eval` cannot run snippets.

## Call JavaScript with typed answers

`ui_web::js` sends the snippets for common calls, so an app writes no
JavaScript:

| Call | Answers on the channel |
|---|---|
| `js::call(channel, "localStorage.getItem", &[args])` | `Done(value)`, awaited if a promise |
| `js::fetch(channel, url, method, body)` | `Done` that `Response::read` reads as status and body |
| `js::ticks(channel, every_ms, count)` | `Message(1)` … `Message(count)`, then `Done(count)` |

`Answer::read(detail)` turns each `Event::Custom` detail into
`Message`, `Done` or `Failed(reason)`. A function name must be dotted
JavaScript identifiers from `globalThis` (`BadName` otherwise), and arguments
are written as JSON, so nothing a caller passes becomes code. A call is
made on its owner, so `document.getElementById` keeps its `this`. The rules
of `script` apply: a custom channel, and only during an event `ui-web`
delivered. There are no handles to live JavaScript objects yet: values cross
as JSON.

A handler that waits needs no channel: `js::call_async(function, args)` and
`js::fetch_async(url, method, body)` are futures that give the value or a
`CallError`. Spawn them with
[`Outbox::spawn`](../ui-state/README.md#async-event-handlers), and the page
stays live during the wait. The call is made when the future is first polled.
`ui.js` returns its answer under the call's own number in an event frame of
kind 255, and the futures it woke go on in that dispatch. An answer whose
future is gone, or whose app has stopped, is dropped.
[The later example](examples/later.rs) awaits a promise of the page and then
a fetch while its counter keeps counting.

## Notifications and location

[`notify`](src/notify.rs) and [`geo`](src/geo.rs) use the same channels.
Listen with `data-on-<channel>` and read each detail with the module's own
`Update::read(detail)`:

| Call | Updates on the channel |
|---|---|
| `notify::request(channel)` | `Permission(Granted)`, `Denied`, `NotAsked` or `Unsupported` |
| `notify::show(channel, &notification)` | `Shown`, `Clicked`, then `Closed`; without permission, only `Permission(…)` |
| `notify::close(channel)` | Takes away the last one shown there |
| `geo::locate(channel, &options)` | One of `At(position)`, `Denied`, `Unavailable` or `TimedOut` |
| `geo::watch(channel, &options)` | `At(position)` for each new place, until `Denied` |
| `geo::stop(channel)` | `Stopped`, the end of the watch |

Browsers ask the person during a click or a key press, and only on HTTPS or
loopback pages. A watch ends with its app; a notification stays. Chrome on
Android shows notifications only through a service worker, which this does not
have, so `show` answers `Failed` there. [The device example](examples/device.rs)
has a button for each call. `test.py` runs it against stand-ins for the two
browser objects.

## Print

`print::page("printed")` opens the browser's print dialog after the event, so
the paper has what the handler changed. `print::part("printed", "bill")`
prints only the element with the id `bill`: from its place in the page, with
its styles, on as many sheets as it needs, also if it scrolls in a frame on
the screen. `js::Answer::read` gives `Done` when the dialog is closed; a
browser does not say whether the person printed. It gives `Failed` if the
page has no such part.

How the paper looks stays with your `@media print` styles. A frame that
scrolls inside the part is not opened. Text that stands directly in an
element around the part leaves an empty line. A page in a sandboxed frame
without `allow-modals` cannot print, and gets no answer.
[The print example](examples/print.rs) does both. `test_print.py` checks the
sheets that Chrome or Chromium makes.

## Share and vibrate

```rust
use ui_web::share::{self, Shared};
use ui_web::vibrate;

share::share("shared", &Shared { title: Some("News"), url: Some("/news"), ..Shared::default() })?;
vibrate::pattern("shaken", &[200, 100, 200])?; // moves, rests, moves; in milliseconds
```

`share` opens the system's share sheet; call it from a click, or the browser
refuses. `share::Outcome::read` says what became of it: `Shared`,
`Dismissed`, `Refused`, `Failed` with a reason, or `Unsupported` in a
browser with no share sheet, where a button that copies the link does the
job. Files cannot be shared yet.

`vibrate::Outcome::read` gives `Accepted`, `Refused` (until the person has
touched the page) or `Unsupported`. A computer with no motor may well say
`Accepted`, so never tell something by vibration alone.
`vibrate::stop("shaken")` ends a pattern.
[The share example](examples/share.rs) does both; `test_share.py` tries each
answer in Chrome or Chromium.

## Heavy work in a browser worker

A handler that computes for a second holds up typing, scrolling and
animations for that second. [`workers`](src/workers.rs) runs a function off the
page's thread instead. Listen with `data-on-<channel>`:

```rust,ignore
fn count_words(text: &str) -> String { /* ... */ }

workers::start("words", count_words, &text)?;
// Later, in on_event for the channel:
match Outcome::read(detail) {
    Some(Outcome::Done(count)) => state.count = count,
    Some(Outcome::Cancelled | Outcome::Failed(_)) | None => {}
}
```

The page hands its compiled module to [`work.js`](work.js):

```js
import {mount} from "./ui.js";
import {workers} from "./work.js";
const module = await WebAssembly.compileStreaming(fetch("app.wasm"));
mount(host, new WebAssembly.Instance(module).exports, {work: workers(module)});
```

The function takes text and gives text, JSON for instance. It runs in an
instance of its own with its own memory: it sees no signal, no DOM and no
`static` the page has set. A panic there is a `Failed` answer and the page goes on.
`cancel` ends the work at any point. New work on the same channel, or the end of the
app, ends it without an answer. Each start makes a worker and an instance, which takes
some milliseconds, so keep short work on the page. A Content Security
Policy needs `worker-src blob:`. [The heavy example](examples/heavy.rs) runs the
same function both ways. `test_work.py` checks in Chrome or Chromium that the page
draws a frame at least every 50 ms during two seconds of work.

## Move things from code

`frames::start("frame")` sends one event before each time the browser
draws, and `frames::read` turns it into the `Frame` that a
`ui_state::motion::Motion` takes. What the app shows for it is on the screen
in that same frame. Stop the frames when nothing moves:

```rust
if let Some(frame) = frames::read(detail)
    && !state.place.advance(frame)
{
    frames::stop("frame")?;
}
```

Each frame also says whether the person asks for less motion
(`prefers-reduced-motion`), and then the motion ends at once, also in the
middle of its way. Each frame runs the handler and draws the view again, so
a change that needs no code, such as a fade on hover, is better a CSS
transition. [The motion example](examples/motion.rs) moves a box by a spring
and shakes it by keyframes. `test_motion.py` checks in Chrome or Chromium
what is drawn in each frame.

## Log to the console

`start` attaches the browser console as a sink of
`ui_state::devtools::log`, so a component logs with the same call on
every platform. After the first render and after each event, `ui.js` reads
what was logged and calls `console.debug`, `info`, `warn` or `error`
with the source and message as `%s` arguments, so no logged text is read
as a console format. To send the records elsewhere, pass `mount` a `log`
option, `log(level, source, message)`. `examples/chatty.rs` logs on every
click, and `test.py` checks that each record reaches the console once.

## Load parts of an app on first use

A route or a heavy component can be its own Wasm app, built apart from the
main one, so the first download holds none of its code. The view renders
`ui_web::lazy::chunk("settings.wasm")` where the part goes, and the page
imports [`lazy.js`](lazy.js) once:

```js
import {mount} from "./ui.js";
import "./lazy.js";
const shell = await WebAssembly.instantiateStreaming(fetch("shell.wasm"));
mount(document.querySelector("main"), shell.instance.exports);
```

| `<ui-lazy src>` | Why |
|---|---|
| Fetches and compiles its chunk the first time one shows | Nothing of the part loads until it is used |
| Reuses the compiled chunk with a fresh instance after that | Returning to a route costs no download; its state starts over |
| Forgets a failed fetch | The next element tries again |
| Is keyed by `src`, so another part replaces it | The old part's app stops rather than changing source in place |
| Takes only a relative path ending in `.wasm`, no `..` | A chunk comes from the app's own site |

It is an `element.js` element: `ui-ready` fires once the part shows, and its
events leave it as any app's do. In [the shell](examples/shell.rs) the
settings route is [its own app](examples/settings.rs);
`test_lazy.py` serves both over HTTP and checks in Chrome that the shell
holds none of the settings code, that the chunk is not fetched before the
route shows, and that it is fetched once across two visits.

## Start from server HTML

The [greeting](examples/greeting.rs) compiles twice. On the server,
`hydration::render::<Greeting>(&state)` produces a host containing the view
and one `data-ui-state` attribute. The regular HTML writer escapes the JSON.
Implement [`Hydrate`](src/hydration.rs) to choose what to save and how to
validate it on the client. Include only public data. The snapshot is visible
to the visitor and can be modified before startup.

The Wasm app exports `ui_hydrate`, which calls `hydration::resume::<Greeting>()`.
Serve the [optional hydration module](hydrate.js) beside the normal host.

```js
import {mount} from "./ui.js";
import {hydrate} from "./hydrate.js";

const {instance} = await WebAssembly.instantiateStreaming(fetch("./greeting.wasm"));
const stop = mount(document.querySelector("[data-ui-state]"), instance.exports, {hydrate});
```

Use an independent host for each server-rendered app. The browser restores
state from the snapshot before registering handlers. A missing or invalid
snapshot fails startup and leaves the server view visible. The browser's HTML
parser joins adjacent text nodes and omits empty ones, so the host restores
those boundaries for child-indexed patches.

A visitor can start typing while Wasm loads. After matching the tree,
the host passes changed text, search, telephone and textarea values to
the app's input handlers, including handlers on ancestors. Controlled
checkboxes, radio groups and selects also replay early edits. The host
follows a radio or select choice by its value if options move. If the
choice vanishes, the model's default wins. A controlled field with a
different input listener discards the old draft.

The host replays edits in document order, skipping fields removed by an
earlier handler.
If one handler suggests a default for a later field, a pending edit in that
field takes priority. If a patch changes a pending field's identity or
input handler, the host discards the old edit before rebinding the node.
The host sends no synthetic DOM events. Passwords and other input types are excluded.

An element with a different id is replaced. The same goes
for a field whose name, form owner attribute or input type changed. This
keeps a draft for one field from being replayed to a different field.
Give similar controls distinct ids or names. The host recovers edited
values. It does not reproduce the original keystrokes.

By default a mismatch logs a warning. Pass `{hydrate, report(path, reason) {}}`
to route or silence reports. Paths start at the app root. The host can correct
text or attributes in place, replace an incompatible subtree, and look one
sibling ahead to repair an extra or missing child. It cannot recover keys
from HTML or infer arbitrary reorders.

`python3 -B stack/ui-web/test.py` also runs the native greeting, hydrates
its actual HTML in Chrome and checks that the first click updates the same
text node. It covers pre-existing edits, selection, merged text, malformed
snapshots and local repairs.

What only the server may have, such as the rule behind a price, goes into
[`ui::server_only!`](../ui/README.md#code-that-only-the-server-has).
[`server_only.rs`](examples/server_only.rs) starts with a price from there, and
the test checks that its Wasm stays the same, byte for byte, when that rule
changes.

## Islands: a static page with a few live parts

A page that hydrates as one app sends the code that draws all of it, even if
one button is live. With islands the page is plain HTML, and only the parts
you mark have code. Mark one on any tag with `island:`:

```rust
use ui_web::hydration::{self, island};

fn likes(first: &Likes) -> Result<Vec<Element>, BuildError> {
    let button = markup!(div { class: "likes", island: island::<Counter>("islands.wasm", "counter", first) })?;
    Ok(vec![head::module("/page.js"), button])
}
```

`Counter` implements `App` and [`Hydrate`](src/hydration.rs), as in the section
above, and the same rules hold for its state: save only what the visitor may
see, and check it in `restore`. The Wasm program exports one function for each
island, named `island_` and the island's name:

```rust
#[unsafe(no_mangle)]
pub extern "C" fn island_counter() -> usize {
    hydration::resume::<Counter>()
}
```

The page can be in the same source. No export calls the functions that draw
it, so the linker leaves them out. `/page.js` is yours and starts the islands.
Serve [`islands.js`](islands.js), `hydrate.js`, `ui.js` and `islands.wasm` in one
folder:

```js
import {islands} from "./islands.js";
islands();
```

`head::module` puts the script in the document's head once, and only on a page
that draws the island. A page without one loads no script and no Wasm.

| Islands | Why |
|---|---|
| All islands of a page come in one Wasm file by default | Nearly all of a small file is the runtime, so a second file costs that again |
| A second file is a second program, named in `island(...)` and in `islands(document, {files: ["islands.wasm", "chart.wasm"]})` | For a heavy island that few pages have |
| Each runs in its own instance | Two of one kind share the download and no state |
| What one emits leaves its tag as a DOM event | The page can pass it to another; there are no shared signals |
| One inside another is refused | Put them side by side, or make the inner one an ordinary part of the outer one's view |
| One that cannot start keeps the server's HTML | `onError(name, error, host)`, an option of `islands`, hears why, by default the console; the others go on |
| Only the files that `islands` was given are loaded, by default `islands.wasm`, each a relative path that ends in `.wasm`, with no `..`; only an `island_` function is called | The page's HTML can't bring in other code |

A file that answers with a redirect is not loaded, since it would come from an
address that the page's script did not name: the island keeps the server's HTML
and `onError` hears it.

If a page shows HTML that other people wrote, take the `data-ui-` attributes out
of it, as well as its scripts. Otherwise it can hold an island of yours with a
state of theirs. `restore` has to refuse what the island must not show, such as
a link that is no `https:` address.

The server looks for an inner island in the view that it draws. If a view adds
one only later, after a click, that part shows without code. A
`data-on-click` outside every island does nothing, since no code hears it. A
click before the island has started is lost; text typed early is kept, as in
the section above.

**When islands are worth it.** On a small page they hardly change the
download. For [the sample page](examples/islands.rs), ten short static sections
and one counter, built with rustc 1.100.1:

| Wasm | Bytes | Gzipped |
|---|---|---|
| The whole page as one app | 152,757 | 70,597 |
| Only the island | 139,544 | 66,500 |

That is 6% less to download. With ten plainer sections it was 3% (60,207 bytes
to 58,347, gzipped). The rest is the runtime, which every island needs. Islands
pay when the static part has a lot of code, such as a long article with charts, a
large catalog or a text formatter, and that code would otherwise be sent. They
also spare the browser the work of drawing the static part a second time to
compare it. If most of a page is live, or its parts share state, hydrate it as
one app.

`test_islands.py` compares the two builds, looks for each section's function by
name, and runs the page in Chrome: a state with a hostile label, damaged states,
missing code, an island inside another. It then plants faults in `islands.js` and
requires that the tests catch each one.

## Stream independent regions

The [native page builder](src/stream.rs) produces pieces for
`http::response::Response::streaming(200, page.render(shell, idle))`.
Set `Content-Type` to `text/html; charset=utf-8`. The stack server flushes
each piece. Disable buffering in any proxy between it and the browser.
Some browsers hold a small shell until a later read. If a load is still
pending after 150 ms of silence, the server can send one eight-byte HTML
comment per page to prompt delivery. This does not delay a ready result or
reset the idle timeout. A buffering client may still wait for the full page.

1. Create the page with `ui_web::stream::Page::new()`. For each load, call
   `page.region(name, fallback)`. It returns a placeholder element and a
   one-use handle, or `None` for a repeated name. Put each placeholder in
   the shell where a div is allowed. Keep slots independent, outside other
   placeholders and mounted apps.
2. Give each load its handle. Call `handle.resolve::<MyApp>(&state)` when
   ready. The app implements `Hydrate` as above. Return the response without
   waiting for the loads. The first piece contains all placeholders, even
   if a result is already queued. Each completion adds one inert template.
3. Place `<script src="/boot.js"></script>` after the slots in the shell.
   Use a short classic script containing `import("/page.js")` to start the
   module while the response is open. Even an async module script can
   wait for the end of the document in some browsers. Serve
   [stream.js](stream.js), ui.js and hydrate.js together. For one app
   type, use the following page.js file.

```js
import {watchStream} from "./stream.js";

const module = WebAssembly.compileStreaming(fetch("/counter.wasm"));
const stop = watchStream(document.querySelector("[data-ui-stream]"), () => module);
```

The watcher reads existing fragments and new ones. It waits for the comment
after each template before displaying the server HTML. The loader receives
the region name and an abort signal. Return a compiled module or a promise
for it. Each region gets a fresh instance. Call `stop()` when leaving the page.

Dropping a handle leaves its fallback visible. The stream ends when all
handles are gone or no piece arrives for `idle` (a `Duration`). A late
`resolve` returns false once the iterator closes. The optional third
argument to `watchStream` accepts `onReady(name, host)` and
`onError(name, error)` callbacks. Other regions remain interactive if a
load or hydration fails.

Run `python3 -B stack/ui-web/test_stream.py` for the [loopback server](tests/stream.rs)
and [browser test](tests/check.js). The server releases the fast part only
after Chrome sees the shell and the slow part only after a working fast click.
