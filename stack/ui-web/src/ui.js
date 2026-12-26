// A frame contains one tree on startup and an ordered list of patches later.
// Every path is relative to the app root. Text nodes count as children.
// `svg` starts the SVG namespace, and `foreignObject`, `desc` and `title`
// hold HTML again, as when the browser parses the same markup. `space` is
// the namespace of the parent's children: null for HTML.
const SVG = "http://www.w3.org/2000/svg";
const PREFIXES = {
    xlink: "http://www.w3.org/1999/xlink",
    xml: "http://www.w3.org/XML/1998/namespace",
    xmlns: "http://www.w3.org/2000/xmlns/",
};

// The parser's HTML integration points in SVG.
const HOLDS_HTML = ["foreignObject", "desc", "title"];

function childSpace(parent) {
    return parent?.namespaceURI === SVG && !HOLDS_HTML.includes(parent.localName) ? SVG : null;
}

// On an SVG node `xlink:href`, `xml:space` and `xmlns` live in their own
// namespaces. On an HTML node the parser keeps them as plain names.
function setAttr(node, name, value) {
    const prefix = name === "xmlns" ? name : name.split(":")[1] === undefined ? null : name.split(":")[0];
    const space = node.namespaceURI === SVG && prefix && Object.hasOwn(PREFIXES, prefix) ? PREFIXES[prefix] : null;
    if (space) node.setAttributeNS(space, name, value);
    else node.setAttribute(name, value);
}

function build(doc, tree, space = null) {
    if (typeof tree === "string") return doc.createTextNode(tree);
    const [tag, attrs, children] = tree;
    const ns = tag === "svg" ? SVG : space;
    const node = ns ? doc.createElementNS(ns, tag) : doc.createElement(tag);
    for (const [name, value] of Object.entries(attrs)) setAttr(node, name, value);
    for (const child of children) node.appendChild(build(doc, child, childSpace(node)));
    return node;
}

function syncAttrs(node, attrs) {
    let changed = false;
    for (const name of node.getAttributeNames()) {
        if (!Object.hasOwn(attrs, name)) {
            node.removeAttribute(name);
            changed = true;
        }
    }
    for (const [name, value] of Object.entries(attrs)) {
        if (node.getAttribute(name) !== value) {
            setAttr(node, name, value);
            changed = true;
        }
    }
    return changed;
}

function move(parent, from, to) {
    const child = parent.childNodes[from];
    // The destination is measured after removing the source.
    const before = parent.childNodes[to + (from < to ? 1 : 0)] ?? null;
    if (parent.moveBefore) {
        parent.moveBefore(child, before);
    } else {
        // Older browsers blur the active element when reparenting it.
        // In a shadow tree the document only knows the outer host.
        const focused = parent.getRootNode().activeElement;
        const restore = child.contains(focused);
        parent.insertBefore(child, before);
        if (restore) focused.focus({preventScroll: true});
    }
}

// During replay a patch can reuse a node for a different field or
// change an ancestor's input handler. Drop the draft before rebinding.
function discardReboundEdits(node, attrs, pending) {
    const changed = name => node.getAttribute(name) !== (attrs[name] ?? null);
    const different = pending.has(node) && (["id", "name", "form"].some(changed) ||
        (node.localName === "input" && node.type !== (attrs.type || "text").toLowerCase()) ||
        (node.type === "radio" && changed("value")));
    if (!different && !changed("data-on-input")) return;
    for (const field of pending) {
        if (!node.contains(field)) continue;
        pending.delete(field);
        if (field.hasAttribute("data-ui-field")) {
            syncField(field);
            continue;
        }
        field.value = field === node && node.localName === "input" ? attrs.value ?? "" : field.defaultValue;
    }
}

// What an input event sends: a Form's checkbox its state, as "true" or
// "false", and any other field its value.
function inputValue(target) {
    return target.type === "checkbox" && target.hasAttribute("data-ui-field")
        ? String(target.checked) : target.value;
}

// A user edit separates live properties from the HTML defaults. Reconcile
// only controls owned by a Form. An echo must not touch the caret or IME.
function syncField(field, pending, composing) {
    if (!field?.hasAttribute("data-ui-field") || pending?.has(field) || composing?.has(field)) return;
    if (field.type === "radio" || field.type === "checkbox") {
        if (field.checked === field.defaultChecked) return;
        field.checked = field.defaultChecked;
        // A rejected radio edit also unchecked the previous selection.
        if (field.type === "radio" && !field.checked) {
            const scope = field.closest("fieldset") ?? field.getRootNode();
            const radios = scope.querySelectorAll('input[type="radio"][data-ui-field]');
            for (const other of radios) {
                if (other.form === field.form && other.name === field.name && other.defaultChecked &&
                    !pending?.has(other)) other.checked = true;
            }
        }
    } else if (field.localName === "select") {
        const option = Array.from(field.options).find(o => o.defaultSelected);
        if (option && !option.selected) option.selected = true;
    } else if (field.type !== "file" && field.value !== field.defaultValue) {
        const {selectionStart, selectionEnd, selectionDirection} = field;
        field.value = field.defaultValue;
        if (selectionStart != null) field.setSelectionRange(selectionStart, selectionEnd, selectionDirection);
    }
}

function apply(host, [op, path, a, b], pending, composing) {
    let node = host.firstChild;
    for (const index of path) {
        // The outer runtime owns the original children. Restore them if
        // this patch needs to descend into a nested app's host.
        active.get(node)?.();
        node = node.childNodes[index];
    }
    if (!node) throw new Error("missing node at " + JSON.stringify(path));
    if (op === "insert" || op === "remove" || op === "move") active.get(node)?.();
    switch (op) {
        case "replace":
            release(node);
            node.replaceWith(build(host.ownerDocument, a, childSpace(node.parentNode)));
            break;
        case "text":
            if (node.nodeType !== Node.TEXT_NODE) throw new Error("expected a text node");
            node.data = a;
            if (node.parentElement?.localName === "textarea") syncField(node.parentElement, pending, composing);
            break;
        case "attrs": {
            if (pending?.size) discardReboundEdits(node, a, pending);
            // After an edit, changing the value attribute only changes the
            // default. An explicit new value should also reach the live input.
            const updateValue = node.localName === "input" && Object.hasOwn(a, "value") &&
                node.getAttribute("value") !== a.value && !pending?.has(node);
            syncAttrs(node, a);
            // Check the final type. Avoid resetting the cursor on input echoes.
            if (node.localName === "option") syncField(node.parentElement, pending, composing);
            else if (node.hasAttribute("data-ui-field")) syncField(node, pending, composing);
            else if (updateValue && node.type !== "file" && node.value !== a.value) node.value = a.value;
            break;
        }
        case "insert":
            if (a > node.childNodes.length) throw new Error("bad insertion index");
            node.insertBefore(build(host.ownerDocument, b, childSpace(node)), node.childNodes[a] ?? null);
            break;
        case "remove":
            release(node.childNodes[a]);
            node.childNodes[a].remove();
            break;
        case "move":
            if (b >= node.childNodes.length) throw new Error("bad move index");
            move(node, a, b);
            break;
        default:
            throw new Error("unknown patch " + op);
    }
}

const active = new WeakMap();

// Removing a DOM node alone would leave nested Wasm instances running.
function release(node) {
    const stop = active.get(node);
    if (stop) stop();
    else for (const child of node.childNodes) release(child);
}

const events = ["click", "input", "submit", "keydown", "compositionstart", "compositionend"];
// The frame kind of any other event a listener names: a custom element's own.
const CUSTOM = 4;
// The answer to a page call the app awaits, by the call's number.
const ANSWER = 255;

const characters = text => Array.from(text).length;

// In a field, offsets into its value; elsewhere, the page's selected text.
function selected(target) {
    const {selectionStart: start, selectionEnd: end, value} = target;
    if (start == null) {
        const text = String(target.ownerDocument.getSelection() ?? "");
        return [0, characters(text), text];
    }
    return [characters(value.slice(0, start)), characters(value.slice(0, end)), value.slice(start, end)];
}

const fileIds = new WeakMap();
let lastFile = 0;
const fileFields = files => Array.from(files ?? []).flatMap(file => {
    if (!fileIds.has(file)) fileIds.set(file, ++lastFile);
    return [fileIds.get(file), file.size, file.lastModified, file.name, file.type];
});
const fingers = list => Array.from(list ?? []).flatMap(t =>
    [t.identifier, t.clientX, t.clientY, t.radiusX, t.radiusY, t.force]);

// The frame kinds from 5 on: every name in `ui_state::events::names`, in
// its order, and the fields `typed.rs` reads. `keys` are the modifiers.
const typed = new Map();
for (const [names, fields] of [
    ["click input submit"],
    ["pointerdown pointerup pointermove pointerover pointerout pointerenter pointerleave pointercancel gotpointercapture lostpointercapture",
        (e, keys) => [keys, e.pointerId, e.isPrimary, e.clientX, e.clientY, e.buttons, e.pressure, e.width, e.height, e.pointerType ?? ""]],
    ["dblclick auxclick contextmenu mousedown mouseup mousemove mouseover mouseout mouseenter mouseleave",
        (e, keys) => [keys, e.clientX, e.clientY, e.button, e.buttons]],
    ["touchstart touchmove touchend touchcancel",
        (e, keys) => [keys, e.touches?.length, ...fingers(e.touches), ...fingers(e.changedTouches)]],
    ["wheel", (e, keys) => [keys, e.deltaX, e.deltaY, e.deltaZ, e.deltaMode, e.clientX, e.clientY]],
    ["keydown keyup", (e, keys) => [keys, e.repeat, e.isComposing, e.key ?? "", e.code ?? ""]],
    ["focus blur focusin focusout", () => []],
    ["copy cut paste", (e, _, target) => {
        const data = e.clipboardData;
        if (e.type !== "paste") return [selected(target)[2]];
        return data?.types.includes("text/plain") ? [data.getData("text/plain")] : [];
    }],
    // Until the drop, a browser tells the kinds of data and no more.
    ["dragstart drag dragend dragenter dragover dragleave drop", (e, keys) => {
        const data = e.dataTransfer;
        const effects = data?.effectAllowed ?? "all";
        const allowed = /all|uninit/.test(effects) ? 7 : /copy/i.test(effects) + 2 * /move/i.test(effects) + 4 * /link/i.test(effects);
        return [keys, e.clientX, e.clientY, allowed, ...fileFields(data?.files),
            ...Array.from(data?.types ?? []).filter(kind => kind !== "Files").flatMap(kind => [kind, data.getData(kind)])];
    }],
    ["play playing pause ended timeupdate durationchange volumechange ratechange seeking seeked waiting canplay canplaythrough loadstart loadeddata loadedmetadata progress stalled suspend emptied abort error",
        (e, _, m) => [m.currentTime, m.duration ?? NaN, m.volume, m.playbackRate, m.muted, m.paused, m.ended]],
    ["animationstart animationend animationiteration animationcancel", e => [e.elapsedTime, e.animationName ?? "", e.pseudoElement ?? ""]],
    ["transitionrun transitionstart transitionend transitioncancel", e => [e.elapsedTime, e.propertyName ?? "", e.pseudoElement ?? ""]],
    ["scroll scrollend", (e, _, target) => [target.scrollTop, target.scrollLeft]],
    ["selectstart select selectionchange", (e, _, target) => selected(target)],
    ["change beforeinput invalid reset",
        (e, _, target) => [typeof target.value === "string" ? inputValue(target) : "", ...fileFields(target.files)]],
]) for (const name of names.split(" ")) typed.set(name, [5 + typed.size, fields]);

// What fingers do goes to `ui_state::gestures`, which answers with one of
// these. The sender is no event's name, so no event can pass for it.
const GESTURES = ["tap", "doubletap", "longpress", "swipe", "pinch"];
const CONTACT = "#contact";
typed.set(CONTACT, [1 << 16, e => e.numbers]);
const PHASES = ["pointerdown", "pointermove", "pointerup", "pointercancel"];
const WAKE = 4;
const LONG_PRESS = 500; // Milliseconds, as `gestures::LONG_PRESS`.

// Runs the app's timers that are due. Not an event's name either.
const TICK = "#tick";
typed.set(TICK, [1 << 17, () => []]);

// A page can make a `CustomEvent` with a standard name. Its data is its
// detail, so it goes as a custom event.
const isTyped = event => typed.has(event.type) && !(event instanceof CustomEvent);

// How many numbers and texts, the numbers as f64, then each text after its
// length. What an event that a script made lacks is zero.
function pack(event, target, encoder) {
    const keys = event.shiftKey | event.ctrlKey << 1 | event.altKey << 2 | event.metaKey << 3;
    const fields = typed.get(event.type)[1](event, keys, target);
    const numbers = fields.filter(field => typeof field !== "string");
    const texts = fields.filter(field => typeof field === "string").map(text => encoder.encode(text));
    const bytes = new Uint8Array(texts.reduce((sum, text) => sum + 4 + text.length, 8 + 8 * numbers.length));
    const view = new DataView(bytes.buffer);
    view.setUint32(0, numbers.length, true);
    view.setUint32(4, texts.length, true);
    numbers.forEach((n, i) => view.setFloat64(8 + 8 * i, n ?? 0, true));
    let at = 8 + 8 * numbers.length;
    for (const text of texts) {
        view.setUint32(at, text.length, true);
        bytes.set(text, at + 4);
        at += 4 + text.length;
    }
    return bytes;
}

// The names after `data-on-` in a tree, an attribute object or a patch,
// other than the events above, which the host always listens for.
function customNames(value, found) {
    if (typeof value === "string" || value === null || typeof value !== "object") return found;
    if (!Array.isArray(value)) {
        for (const name of Object.keys(value)) {
            const type = name.startsWith("data-on-") ? name.slice(8) : null;
            if (type && !events.includes(type)) found.add(type);
        }
        return found;
    }
    if (typeof value[0] === "string" && value.length === 3 && Array.isArray(value[2])) {
        customNames(value[1], found);
        for (const child of value[2]) customNames(child, found);
        return found;
    }
    for (const part of value) customNames(part, found);
    return found;
}

// Use one WebAssembly instance per host. Call the returned function to unmount.
// `emit(name, detail)` gets each event the app emits, after its patches.
// Scripts the app runs (`ui_web::script`) follow, as async function bodies:
// a page whose Content Security Policy forbids `unsafe-eval` cannot run them.
// What the app logs (`ui_state::devtools::log`) goes to the console, or to
// `log(level, source, message)` when given.
// `work` is `workers(module)` from `work.js`, for an app with heavy work.
export function mount(host, app, {hydrate, report, emit, log, work} = {}) {
    if (active.has(host) || active.has(app)) throw new Error("already mounted");
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8", {fatal: true});

    function bytes(length) {
        // Get the pointer first: allocating may grow memory and detach its old buffer.
        const address = app.ui_bytes(length);
        return new Uint8Array(app.memory.buffer, address, length);
    }

    function frame(length) {
        if (!length) throw new Error("ui-web: dispatch failed");
        return JSON.parse(decoder.decode(bytes(length)));
    }

    // Source and message go as %s arguments: no logged text is a format.
    const methods = {trace: "debug", debug: "debug", info: "info", warn: "warn", error: "error"};
    function drain() {
        const length = app.ui_log?.() ?? 0;
        if (!length) return;
        for (const [level, source, message] of JSON.parse(decoder.decode(bytes(length)))) {
            if (log) log(level, source, message);
            else console[methods[level] ?? "log"]("%s: %s", source, message);
        }
    }

    // The user's languages, the best first, one per line for `languages()`.
    function sendLanguages() {
        const list = encoder.encode((navigator.languages ?? []).join("\n"));
        const address = app.ui_languages(list.length);
        new Uint8Array(app.memory.buffer, address, list.length).set(list);
    }

    // The browser tells the window. The app hears it on its root element,
    // as any custom event, once `languages()` has the new list.
    const view = host.ownerDocument.defaultView;
    function languagesChanged() {
        sendLanguages();
        host.firstElementChild?.dispatchEvent(new CustomEvent("languagechange", {detail: navigator.languages}));
    }

    // The window's size and preferences, for `ui_web::window`. They are there
    // before `ui_start` and again on each change.
    const dark = view?.matchMedia?.("(prefers-color-scheme: dark)");
    const calm = view?.matchMedia?.("(prefers-reduced-motion: reduce)");
    function sendWindow() {
        const scheme = dark?.matches ? "dark" : "light";
        const motion = calm?.matches ? "reduce" : "no-preference";
        const text = encoder.encode(`${view?.innerWidth ?? 0} ${view?.innerHeight ?? 0} ${scheme} ${motion}`);
        const address = app.ui_window(text.length);
        new Uint8Array(app.memory.buffer, address, text.length).set(text);
    }
    function windowChanged() {
        sendWindow();
        host.firstElementChild?.dispatchEvent(new CustomEvent("window-change", {detail: {}}));
    }

    // An attribute callback can fire before later moves in the same
    // frame. Only dispatch against the completed tree.
    let applying = false;
    const composing = new WeakSet();
    function handle(event) {
        if (applying) return;
        // Selecting or dragging text starts at a text node, which has no
        // listeners.
        const inText = event.target.nodeType === Node.TEXT_NODE && isTyped(event) && !events.includes(event.type);
        const field = inText ? event.target.parentNode : event.target;
        if (event.type === "compositionstart") {
            if (field.hasAttribute?.("data-ui-field")) composing.add(field);
            return;
        }
        if (event.type === "compositionend") {
            if (composing.delete(field) && field.value !== field.defaultValue) deliver("input", field, event);
            return;
        }
        // Heard twice, handled once: a standard event that bubbles waits
        // until the elements inside have had it, as a click does.
        const early = event.eventPhase === Event.CAPTURING_PHASE;
        if (listening.has(event.type) && early === (isTyped(event) && event.bubbles)) return;
        deliver(event.type, field, event);
    }

    // The document, not an element, hears that the selection outside a
    // field changed. A field's own event reaches the host by itself.
    const page = host.ownerDocument;
    function handleSelection(event) {
        if (applying || event.target !== page || page.activeElement?.selectionStart != null) return;
        const node = page.getSelection()?.anchorNode;
        deliver(event.type, node?.nodeType === Node.TEXT_NODE ? node.parentNode : node, event);
    }

    // A custom event need not bubble, but every event passes its target's
    // ancestors while capturing, so the host still sees it. Not passive:
    // an app may prevent a scroll that a touch or a wheel starts.
    const listening = new Set();
    let following = false;
    function listen(names) {
        for (const type of names) {
            if (listening.has(type)) continue;
            listening.add(type);
            host.addEventListener(type, handle, {capture: true, passive: false});
            if (typed.has(type)) host.addEventListener(type, handle, {passive: false});
            if (type === "selectionchange") page.addEventListener(type, handleSelection);
            if (GESTURES.includes(type) && !following) {
                following = true;
                followAll(host, "addEventListener");
            }
        }
    }

    // Fingers and pens, from the first that goes down on an element with a
    // gesture listener until the last one lifts. The document hears the
    // rest of a touch even if a patch removes the element under it.
    const down = new Set();
    let touched = null, touch = 0, wake = 0;
    function contact(phase, id, x, y, time) {
        if (deliver(CONTACT, touched, {type: CONTACT, numbers: [phase, id, touch, x, y, time / 1000]})) return true;
        // Not a listener's, or gone. The next touch starts over.
        down.clear();
        touched = null;
        touch++;
        return false;
    }
    function follow(event) {
        if (applying || event.pointerType === "mouse") return;
        const {pointerId: id, timeStamp: time} = event;
        const phase = PHASES.indexOf(event.type);
        if (phase === 0) {
            if (!down.size) {
                if (event.target !== touched) touch++;
                touched = event.target;
                clearTimeout(wake);
                // A timer can run a little early.
                const due = time + LONG_PRESS;
                wake = setTimeout(() => down.size && contact(WAKE, 0, 0, 0, Math.max(performance.now(), due)), LONG_PRESS);
            }
            down.add(id);
        } else if (!down.has(id)) return;
        if (phase > 1) down.delete(id);
        // A double tap comes after the tap that makes it.
        if (contact(phase, id, event.clientX, event.clientY, time) && phase === 2) contact(WAKE, 0, 0, 0, time);
    }
    function followAll(target, change) {
        target[change]("pointerdown", follow, true);
        for (const type of PHASES.slice(1)) page[change](type, follow, true);
    }

    // The app's timers go by the page's clock, and the page wakes the app when
    // the next one is due. It asks once at the start; an app without timers is
    // not woken again.
    let alarm = 0;
    const tellTime = () => app.ui_clock?.(performance.now());
    const tick = () => deliver(TICK, host, {type: TICK});

    // True if the app was asked: an element on the way up listens.
    function deliver(type, target, event, pending, draft, call) {
        const names = type === CONTACT ? GESTURES : [type];
        const path = [];
        let handled = type === TICK;
        // event.target is retargeted at a shadow boundary. The component's
        // internal nodes have no indices in the app's tree.
        for (let node = target; node !== host; node = node.parentNode) {
            if (!node || active.has(node)) return; // Event inside another mounted app.
            if (node.nodeType !== Node.ELEMENT_NODE) return;
            handled ||= names.some(name => node.hasAttribute("data-on-" + name));
            const parent = node.parentNode;
            if (!parent) return;
            if (parent !== host) path.push(Array.prototype.indexOf.call(parent.childNodes, node));
        }
        if (!handled && call === undefined) return;
        let emitted = [], scripts = [];
        try {
            // Little-endian words: kind, child count, child indices, then
            // a pair of signed coordinates or the remaining UTF-8 bytes. A
            // custom event's name comes first, after its length.
            const short = events.indexOf(type);
            const kind = call !== undefined ? ANSWER : short >= 0 && short < CUSTOM ? short : isTyped(event) ? typed.get(type)[0] : CUSTOM;
            const text = kind === 1 ? draft ?? inputValue(target) : kind === 3 ? event.key :
                kind === CUSTOM || kind === ANSWER ? detailJson(event) : "";
            const name = kind === CUSTOM ? encoder.encode(type) : null;
            const payload = name ? concat(name, encoder.encode(text)) :
                kind > CUSTOM && kind !== ANSWER ? pack(event, target, encoder) : encoder.encode(text ?? "");
            const offset = 8 + 4 * path.length + (name ? 4 : 0);
            const input = bytes(offset + (kind === 0 ? 8 : payload.length));
            const words = new DataView(input.buffer, input.byteOffset, input.byteLength);
            words.setUint32(0, kind, true);
            words.setUint32(4, call ?? path.length, true);
            path.reverse().forEach((child, i) => words.setUint32(8 + 4 * i, child, true));
            if (name) words.setUint32(offset - 4, name.length, true);
            if (kind === 0) {
                words.setInt32(offset, event.clientX ?? 0, true);
                words.setInt32(offset + 4, event.clientY ?? 0, true);
            } else {
                input.set(payload, offset);
            }
            tellTime();
            const [stop, prevent, patches, out = [], queued = [], wait] = frame(app.ui_event());
            emitted = out;
            scripts = queued;
            if (wait !== undefined) {
                clearTimeout(alarm);
                if (wait !== null) alarm = setTimeout(tick, wait);
            }
            // A gesture is not the browser's, and has nothing to stop.
            if (stop) event?.stopPropagation?.();
            if (prevent) event?.preventDefault?.();
            if (patches === null) throw new Error("ui-web: runaway event");
            applying = true;
            try {
                for (const change of patches) {
                    if (!live) break;
                    apply(host, change, pending, composing);
                    if (change[0] !== "remove" && change[0] !== "move" && change[0] !== "text") {
                        listen(customNames(change.slice(2), new Set()));
                    }
                }
                // A refused edit can leave the model unchanged with no patches.
                if (live && kind === 1 && host.contains(target)) syncField(target, pending, composing);
            } finally {
                applying = false;
            }
        } catch (error) {
            // The runtime and the DOM may now disagree. Stop taking events.
            unmount();
            throw error;
        }
        // Outside the try: a page's listener that throws is the page's error.
        // Logs first: a page's listener that throws must not lose them.
        drain();
        if (live) for (const [name, detail] of emitted) emit?.(name, detail);
        for (const [op, name, value] of scripts) {
            if (!live) break;
            if (op === "run") run(name, value);
            else if (op === "ask") ask(name, value);
            else channels.get(name)?.take(value);
        }
        return true;
    }

    // One snippet per channel name; each answer reaches the app as the
    // custom event `name` on its root element. As with a message port, a
    // post waits until the snippet sets `onmessage`. `signal` aborts when the
    // app stops or on the next task after another snippet takes the name.
    const channels = new Map();
    function run(name, code) {
        let receive = null;
        const waiting = [];
        const end = new AbortController();
        const take = message => receive ? receive(message) : waiting.push(message);
        const port = {take, end};
        // `send` belongs only to the current snippet; its own completion may
        // still be due when another run takes the name in the same event.
        // Once the next task starts, a replaced port is aborted and can no
        // longer answer at all.
        const answer = (detail, own = false) => {
            if (live && !port.end.signal.aborted && (own || channels.get(name) === port)) {
                host.firstElementChild?.dispatchEvent(new CustomEvent(name, {detail}));
            }
        };
        const channel = {
            signal: end.signal,
            send: message => answer({message: message ?? null}),
            work(index, input) {
                if (!work) throw new Error("mount was given no `work`");
                return work(index, input, end.signal);
            },
            get onmessage() { return receive; },
            set onmessage(handler) {
                receive = handler;
                while (receive && waiting.length) receive(waiting.shift());
            },
        };
        const previous = channels.get(name);
        if (previous) setTimeout(() => previous.end.abort(), 0);
        channels.set(name, port);
        // A later microtask, so the snippet never runs inside a dispatch.
        Promise.resolve()
            .then(() => new AsyncFunction("channel", code)(channel))
            .then(result => answer({result: result ?? null}, true),
                  error => answer({error: String(error?.message ?? error)}, true))
            .finally(() => {
                if (channels.get(name) === port) channels.delete(name);
            });
    }

    // A call the app awaits has no channel: its one answer goes back by number.
    function ask(call, code) {
        Promise.resolve()
            .then(() => new AsyncFunction(code)())
            .then(result => ({result: result ?? null}), error => ({error: String(error?.message ?? error)}))
            .then(detail => {
                if (live) deliver("answer", host, {detail}, undefined, undefined, call);
            });
    }

    let live = false;
    const saved = host.ownerDocument.createDocumentFragment();
    function unmount() {
        if (!live) return;
        live = false;
        for (const {end} of channels.values()) end.abort();
        channels.clear();
        active.delete(host);
        active.delete(app);
        for (const type of events) host.removeEventListener(type, handle);
        for (const type of listening) {
            host.removeEventListener(type, handle, true);
            host.removeEventListener(type, handle);
        }
        page.removeEventListener("selectionchange", handleSelection);
        followAll(host, "removeEventListener");
        clearTimeout(wake);
        clearTimeout(alarm);
        listening.clear();
        view?.removeEventListener("languagechange", languagesChanged);
        if (app.ui_window) {
            view?.removeEventListener("resize", windowChanged);
            dark?.removeEventListener("change", windowChanged);
            calm?.removeEventListener("change", windowChanged);
        }
        release(host);
        app.ui_stop();
        host.replaceChildren(saved);
    }

    try {
        // An app that gets its frames from another program has no such export.
        if (app.ui_languages) sendLanguages();
        if (app.ui_window) sendWindow();
        tellTime();
        const first = hydrate ? null : frame(app.ui_start());
        const root = hydrate ? null : build(host.ownerDocument, first, childSpace(host));
        if (!hydrate) release(host);
        for (let parent = host.parentNode; parent; parent = parent.parentNode) {
            if (active.has(parent)) {
                if (hydrate) throw new Error("ui-web: hydration needs an independent host");
                while (host.firstChild) saved.appendChild(host.firstChild);
                break;
            }
        }
        const edits = hydrate?.(host, app, {frame, build, childSpace, syncAttrs, report, release});
        live = true;
        active.set(app, unmount);
        active.set(host, unmount);
        if (root) host.replaceChildren(root);
        for (const type of events) host.addEventListener(type, handle);
        if (app.ui_languages) view?.addEventListener("languagechange", languagesChanged);
        if (app.ui_window) {
            view?.addEventListener("resize", windowChanged);
            dark?.addEventListener("change", windowChanged);
            calm?.addEventListener("change", windowChanged);
        }
        drain();
        if (first) listen(customNames(first, new Set()));
        else for (const node of host.querySelectorAll("*")) {
            listen(customNames(Object.fromEntries(node.getAttributeNames().map(n => [n, ""])), new Set()));
        }
        // A handler can move or remove another edited field, or suggest a
        // default for it. Keep each draft until its own turn to dispatch.
        if (edits) {
            const pending = new Set(edits);
            // Changing an option or radio default can change a sibling's
            // live selection, so capture each edit before the first patch.
            const drafts = new Map(Array.from(pending, field => [field, inputValue(field)]));
            for (const field of pending) {
                pending.delete(field);
                if (host.contains(field)) deliver("input", field, undefined, pending, drafts.get(field));
            }
        }
        // The first frame does not say when a timer it started is due. An app
        // that takes no time has none.
        if (live && app.ui_clock) tick();
    } catch (error) {
        if (live) unmount();
        else app.ui_stop();
        throw error;
    }
    return unmount;
}

// A detail that JSON cannot carry (a cycle, a function) arrives as null.
function detailJson(event) {
    try {
        return JSON.stringify(event?.detail ?? null) ?? "null";
    } catch {
        return "null";
    }
}

function concat(a, b) {
    const both = new Uint8Array(a.length + b.length);
    both.set(a);
    both.set(b, a.length);
    return both;
}

const AsyncFunction = (async () => {}).constructor;

// For a client that gets its frames from elsewhere, a socket say (`ui-live`).
export {apply, build, childSpace, inputValue, syncField};
