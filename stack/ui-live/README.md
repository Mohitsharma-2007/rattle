# ui-live

A server-driven page ([#343](https://github.com/openrattleorg/rattle/issues/343)). The [`ui-state`](../ui-state/README.md) app runs on the server, one session per browser, and drives the page over a WebSocket. The browser gets `live.js`, a small client that applies the server's patches with [`ui-web`](../ui-web/README.md)'s own `apply` and sends events back. It needs no wasm bundle, and the app's code and data never leave the server.

```rust
fn js(source: &'static str) -> Handler {
    Box::new(move |_: &Call| Response::text(200, source).header("Content-Type", "text/javascript").expect("a valid field"))
}

let live = Arc::new(ui_live::Live::<Counter>::new(|| 0));
let router = Router::new()
    .route("GET", "/live", live.handler())
    .route("GET", "/live.js", js(ui_live::CLIENT))
    .route("GET", "/ui.js", js(ui_live::UI));
```

```html
<div id="app"></div>
<script type="module">
  import {connect} from "/live.js";
  connect(document.getElementById("app"), `ws://${location.host}/live`);
</script>
```

| What it keeps | Why |
|---|---|
| After each frame, the browser shows the server's view | Patches are applied only to the tree they were made from |
| A dropped socket reconnects with its session and gets the state it left, and the whole view | Nothing is lost when a phone changes network |
| An event sent against an older view gets the whole tree, and does not run | Its path could name another element by now |
| An unknown or expired session gets a new one; ids are 128 random bits | Nobody can guess their way into another browser's session |
| A second connection to a session takes it over; the first is closed | One tab drives a session at a time |
| A handler that panics ends only its own session | Its state may be half changed |
| A page of another site cannot open the socket (`Origin` must match `Host`) | Its page cannot drive a session in a visitor's browser |
| A dropped session is kept for `KEEP` (5 minutes), and at most `MAX_SESSIONS` are kept | Memory stays bounded |

The events delivered are those `ui-web` delivers: click, input, submit and keydown. An input sends what `ui-web`'s would: a form field's checkbox its checked state, as `"true"` or `"false"`, and any other field its value. After an input's answer the field shows the server's view, so an edit the app refused is undone, unless a newer edit of the same field is still to be sent. A handled submit never leaves the page, because the server's answer comes too late to cancel it. The socket is plain `ws://` until the server has TLS: put a proxy that ends TLS in front of it.

```sh
stack/test.sh ui-live
node stack/ui-live/test_live.mjs
python3 -B stack/ui-live/test.py
```

The first command builds the crates and runs their tests: a counter over a real socket, dropped and reconnected. The second runs `live.js` under node with a fake connection, fake timers and a fake page: a dropped connection reconnects, `stop()` cancels a retry that waits or that already fired, a refused input restores the server view unless a newer input is waiting, and a queued keydown does not hold that restoration back; it is not run by `stack/test.sh` or CI. The third runs `live.js` in headless Chrome (set `CHROME` if needed) against a real server, [examples/form.rs](examples/form.rs): its checkboxes reach the server as checked or not, a refused edit goes back to the server's view, and drafts typed while an event is in flight are kept. CI does not run the browser test yet.
