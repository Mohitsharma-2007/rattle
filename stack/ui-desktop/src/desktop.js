// Runs ui.js in a desktop window. There the app is in the program, not in a
// WebAssembly instance, so each call that ui.js makes on the app is a request
// to the program. The requests are synchronous, as the calls are: a handler's
// answer is there in time to cancel the browser's own action.
import {mount} from "/__app/ui.js";

// What ui.js reads and writes as the app's memory.
let memory = new Uint8Array(0);

function ask(call, body) {
    const request = new XMLHttpRequest();
    request.open("POST", "/__app/" + call, false);
    request.send(body);
    // An empty frame makes ui.js stop the app and say that the dispatch failed.
    memory = request.status === 200 ? new TextEncoder().encode(request.responseText) : new Uint8Array(0);
    return memory.length;
}

// The size and the preferences that the program knows of this window. It gets them before the app starts, and
// again when one of them changes.
const dark = matchMedia("(prefers-color-scheme: dark)");
const calm = matchMedia("(prefers-reduced-motion: reduce)");
let told = "";
function tell() {
    const scheme = dark.matches ? "dark" : "light", motion = calm.matches ? "reduce" : "no-preference";
    const now = [innerWidth, innerHeight, scheme, motion].join(" ");
    if (now === told) return false;
    // Not `ask`: an answer the app has yet to read stays in `memory`.
    const request = new XMLHttpRequest();
    request.open("POST", "/__app/window", false);
    request.send(now);
    told = now;
    return true;
}

// The program runs one app, for the page itself. In a frame, the page would start it again and leave the
// outer page showing an app that is gone.
if (window === window.top) mount(document.getElementById("app"), {
    get memory() {
        return {buffer: memory.buffer};
    },
    ui_bytes(length) {
        if (length !== memory.length) memory = new Uint8Array(length);
        return 0;
    },
    ui_start() {
        tell();
        return ask("start");
    },
    ui_event: () => ask("event", memory),
    // The program has a clock of its own.
    ui_clock() {},
    ui_log: () => ask("log"),
    ui_stop: () => ask("stop"),
});

// What the program runs in this page when something happens to the window (windows.rs) or the user is done with a
// panel (dialog.rs). The app hears of it as
// an event on its root element. With `ask`, the window closes unless a handler cancels the event; the program
// waits for the answer without stopping, so other windows go on.
if (window === window.top) globalThis.__app = (name, detail, ask) => {
    const event = new CustomEvent(name, {detail, cancelable: ask});
    const close = document.getElementById("app").firstElementChild?.dispatchEvent(event) ?? true;
    if (ask) fetch("/__app/" + (close ? "close" : "keep"), {method: "POST"});
};

if (window === window.top) {
    const changed = () => {
        if (tell()) globalThis.__app("window-change", {}, false);
    };
    addEventListener("resize", changed);
    for (const preference of [dark, calm]) preference.addEventListener("change", changed);
}

// Going back can bring this page back as it was, while the app has since been started again for another page.
addEventListener("pageshow", event => {
    if (event.persisted) location.reload();
});