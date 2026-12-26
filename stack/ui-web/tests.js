function check(ok, message) {
    if (!ok) throw new Error(message);
}

function counter_updates_in_browser(host, wasm) {
    const app = new WebAssembly.Instance(wasm).exports;
    const stop = mount(host, app);
    const button = host.querySelector("button");
    const span = button.querySelector("span");
    const text = span.firstChild;
    check(button.textContent === "Count 0", "initial counter");
    text.dispatchEvent(new Event("click", {bubbles: true}));
    check(button.textContent === "Count 0", "text targets do not trigger ancestor handlers");
    const observer = new MutationObserver(() => {});
    observer.observe(host, {childList: true, characterData: true, subtree: true});
    span.click(); // The handler belongs to the button, not the span.
    const writes = observer.takeRecords();
    observer.disconnect();
    check(host.textContent === "Count 1", "counter click");
    check(writes.length === 1 && writes[0].target === text, "one existing text node changed");

    // A new descendant with its own handler must win. Only one app receives it.
    const other = new WebAssembly.Instance(wasm).exports;
    const detach = mount(span, other);
    span.querySelector("button").click();
    check(span.textContent === "Count 1", "nested event");
    detach();
    check(span.firstChild === text, "nested unmount restored parent content");

    const second = mount(span, other);
    button.click(); // The parent now needs to update the nested host's contents.
    check(!other.ui_bytes(1) && span.firstChild === text && text.data === "2", "parent resumed");
    second();

    mount(span, other);
    const orphan = span.firstChild;
    stop();
    orphan.click();
    check(!other.ui_bytes(1) && !span.querySelector("button"), "nested app released with parent");
    check(!host.firstChild && !app.ui_bytes(1), "unmount released the page");
    const again = mount(host, app);
    stop(); // A stale disposer cannot tear down the new app.
    host.firstChild.click();
    check(host.textContent === "Count 1", "one listener after remount");
    again();

    // Discarding a branch must also retire any apps mounted below it.
    for (const patch of [["remove", [], 0], ["replace", [0], "new"]]) {
        host.replaceChildren(build(host.ownerDocument, ["div", {}, [["section", {}, [["p", {}, []]]]]]));
        const nested = host.querySelector("p");
        mount(nested, other);
        apply(host, patch);
        check(!other.ui_bytes(1) && !nested.firstChild, "discarded branch released its app");
    }
    host.replaceChildren();
}

// The chart of `an_svg_chart_renders_with_svg_names_and_namespaces` in
// stack/ui: built from a frame, and parsed from the markup the server sends.
function svg_chart_builds_in_its_namespace(host) {
    const SVG_NS = "http://www.w3.org/2000/svg", HTML_NS = "http://www.w3.org/1999/xhtml";
    const XLINK_NS = "http://www.w3.org/1999/xlink";
    const bar = height => ["rect", {x: "10", y: "0", width: "30", height, fill: "url(#fill)"}, []];
    const tree = height => ["figure", {}, [["svg", {xmlns: SVG_NS, viewBox: "0 0 100 50", preserveAspectRatio: "none"}, [
        ["defs", {}, [["linearGradient", {id: "fill", gradientUnits: "userSpaceOnUse"}, [
            ["stop", {offset: "0", "stop-color": "#f74c00"}, []]]]]],
        bar(height),
        ["rect", {x: "60", y: "0", width: "30", height: "20"}, []],
        ["a", {"xlink:href": "#total"}, [["text", {x: "50", y: "48", textLength: "40"}, ["Sales"]]]],
        ["foreignObject", {width: "100", height: "10"}, [["p", {}, ["2026"]]]],
    ]]]];
    const markup = '<figure><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50" preserveAspectRatio="none">' +
        '<defs><linearGradient id="fill" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#f74c00"></stop></linearGradient></defs>' +
        '<rect x="10" y="0" width="30" height="40" fill="url(#fill)"></rect><rect x="60" y="0" width="30" height="20"></rect>' +
        '<a xlink:href="#total"><text x="50" y="48" textLength="40">Sales</text></a>' +
        '<foreignObject width="100" height="10"><p>2026</p></foreignObject></svg></figure>';
    const parsed = document.createElement("div");
    parsed.innerHTML = markup;
    host.replaceChildren(document.createTextNode(""));
    apply(host, ["replace", [], tree("40")]);
    const describe = root => [...root.querySelectorAll("*")].map(node =>
        [node.localName, node.namespaceURI, ...[...node.attributes].map(a => `${a.namespaceURI} ${a.name}=${a.value}`)].join(" "));
    const built = describe(host), read = describe(parsed);
    check(JSON.stringify(built) === JSON.stringify(read), "built and parsed SVG differ:\n" + built.join("\n") + "\n--\n" + read.join("\n"));
    const svg = host.querySelector("svg");
    check(svg.namespaceURI === SVG_NS && svg.querySelector("linearGradient")?.namespaceURI === SVG_NS, "svg namespace");
    check(svg.querySelector("foreignObject p").namespaceURI === HTML_NS, "foreignObject holds HTML");
    check(svg.querySelector("a").getAttributeNS(XLINK_NS, "href") === "#total", "xlink:href in its namespace");
    check(svg.viewBox.baseVal.width === 100 && svg.querySelector("text").textLength.baseVal.value === 40, "camelCase attributes take effect");
    // An attribute bound to a signal changes in place: the bar grows.
    const rect = svg.querySelector("rect");
    apply(host, ["attrs", [0, 1], bar("45")[1]]);
    check(svg.querySelector("rect") === rect && rect.height.baseVal.value === 45, "bar height updated in place");
    // Nodes inserted into the SVG later are SVG too.
    apply(host, ["insert", [0], 2, ["circle", {r: "3"}, []]]);
    check(svg.childNodes[2].namespaceURI === SVG_NS && svg.childNodes[2].r.baseVal.value === 3, "inserted circle is SVG");
    host.replaceChildren();
}

// The parser's other HTML integration points, SVG `title` and `desc`, hold
// HTML too. It puts `xml:lang` and the like in their namespaces only on SVG
// nodes: on an HTML node they are plain names.
function svg_integration_points_and_html_attributes(host) {
    const tree = ["div", {}, [
        ["svg", {}, [
            ["title", {}, [["b", {}, ["x"]]]],
            ["desc", {}, [["span", {}, ["y"]], ["svg", {}, [["g", {}, []]]]]],
            ["a", {"xlink:href": "#a", "xml:space": "preserve"}, [["text", {}, [["tspan", {}, ["t"]]]]]],
        ]],
        ["p", {"xml:lang": "fr", "xmlns": "http://www.w3.org/1999/xhtml", "xlink:href": "#b"}, ["z"]],
    ]];
    const markup = '<div><svg><title><b>x</b></title><desc><span>y</span><svg><g></g></svg></desc>' +
        '<a xlink:href="#a" xml:space="preserve"><text><tspan>t</tspan></text></a></svg>' +
        '<p xml:lang="fr" xmlns="http://www.w3.org/1999/xhtml" xlink:href="#b">z</p></div>';
    const parsed = document.createElement("div");
    parsed.innerHTML = markup;
    const describe = root => [...root.querySelectorAll("*")].map(node =>
        [node.localName, node.namespaceURI, ...[...node.attributes].map(a => `${a.namespaceURI} ${a.name}=${a.value}`)].join(" "));
    host.replaceChildren(document.createTextNode(""));
    apply(host, ["replace", [], tree]);
    const built = describe(host), read = describe(parsed);
    check(JSON.stringify(built) === JSON.stringify(read), "built and parsed differ:\n" + built.join("\n") + "\n--\n" + read.join("\n"));
    // Nodes inserted later follow the same rule as nodes built at once.
    apply(host, ["insert", [0, 0, 0], 1, ["i", {"xml:lang": "de"}, []]]);
    const late = host.querySelector("title i");
    check(late.namespaceURI === "http://www.w3.org/1999/xhtml" && late.getAttributeNode("xml:lang").namespaceURI === null,
        "inserted into a title: HTML with plain attribute names");
    host.replaceChildren();
}

function patch_kinds_preserve_nodes(host) {
    host.replaceChildren(document.createTextNode(""));
    apply(host, ["replace", [], ["section", {}, ["a", ["input", {id: "old"}, []]]]]);
    const list = host.firstChild;
    const field = list.lastChild;
    field.value = "edited";
    field.focus();
    apply(host, ["move", [], 1, 0]);
    check(list.firstChild === field && document.activeElement === field, "identity and focus");
    apply(host, ["attrs", [0], {title: "日本語"}]);
    check(!field.hasAttribute("id") && field.title === "日本語", "attribute update");
    apply(host, ["insert", [], 1, ["b", {}, ["<i>⚙</i>"]]]);
    check(list.querySelector("b").firstChild.data === "<i>⚙</i>", "literal text");
    apply(host, ["move", [], 0, 2]);
    apply(host, ["remove", [], 1]);
    check(list.lastChild === field && field.value === "edited", "forward move and removal");
    check(list.textContent === "<i>⚙</i>" && list.childNodes.length === 2, "final tree");

    // Exercise the insertBefore fallback even on browsers with moveBefore.
    const shadow = host.appendChild(document.createElement("div")).attachShadow({mode: "open"});
    shadow.appendChild(list);
    list.moveBefore = undefined;
    field.focus();
    field.setSelectionRange(1, 4, "backward");
    apply(shadow, ["move", [], 1, 0]);
    check(shadow.activeElement === field && list.firstChild === field && field.value === "edited" &&
          field.selectionStart === 1 && field.selectionEnd === 4 && field.selectionDirection === "backward",
          "fallback preserves focus and selection in a shadow root");
    host.replaceChildren();

    // A changed value can clear a draft after submit. A matching echo
    // or an unrelated patch must leave the user's edit alone.
    host.appendChild(build(document, ["input", {value: "old"}, []]));
    const input = host.firstChild;
    input.focus();
    input.value = "draft";
    input.setSelectionRange(1, 3);
    apply(host, ["attrs", [], {value: "old", title: "editing"}]);
    check(input.value === "draft", "unchanged default preserves edits");
    apply(host, ["attrs", [], {value: "draft"}]);
    check(input.selectionStart === 1 && input.selectionEnd === 3, "echo preserves selection");
    apply(host, ["attrs", [], {value: ""}]);
    check(input.value === "" && input.defaultValue === "", "clear a dirty input");
    apply(host, ["attrs", [], {value: "ignored", type: "file"}]);
    check(input.type === "file" && input.value === "", "never assign a file path");
    host.replaceChildren();
}

// A custom element can send input from inside setAttribute. Ignore it
// while the DOM still has a mix of old and new node positions.
function rendering_cannot_trigger_another_dispatch(host) {
    customElements.define("step-box", class extends HTMLElement {
        static observedAttributes = ["data-step"];
        attributeChangedCallback(name, before, value) {
            if (value === "1") this.dispatchEvent(new Event("input", {bubbles: true}));
        }
    });
    const memory = new WebAssembly.Memory({initial: 1});
    const bytes = new Uint8Array(memory.buffer);
    const put = value => new TextEncoder().encodeInto(JSON.stringify(value), bytes).written;
    const attrs = step => ({"data-on-click": "add", "data-on-input": "add", "data-step": String(step)});
    let step = 0;
    let depth;
    const stop = mount(host, {
        memory,
        ui_bytes: () => 0,
        ui_start: () => put(["step-box", attrs(0), ["0"]]),
        ui_event() {
            depth = new DataView(memory.buffer).getUint32(4, true);
            step++;
            return put([false, false, [["attrs", [], attrs(step)], ["text", [0], String(step)]]]);
        },
        ui_stop() {},
    });
    host.firstChild.click();
    check(host.firstChild.dataset.step === "1" && host.textContent === "1", "atomic frame");
    host.firstChild.dispatchEvent(new Event("input", {bubbles: true}));
    check(host.firstChild.dataset.step === "2" && host.textContent === "2", "input after frame");
    const shadow = host.firstChild.attachShadow({mode: "open"});
    shadow.appendChild(document.createElement("button")).click();
    check(step === 3 && depth === 0, "the custom element is the target in the app tree");
    stop();
}

function hydrate_and_click(host, wasm) {
    const instance = () => new WebAssembly.Instance(wasm).exports;
    const original = host.cloneNode(true);
    const title = host.querySelector("h1");
    const field = host.querySelector("input");
    const button = host.querySelector("button");
    const count = button.firstChild;
    field.value = "in progress";
    field.focus();
    field.setSelectionRange(2, 5);
    const writes = new MutationObserver(() => {});
    writes.observe(host, {subtree: true, childList: true, attributes: true, characterData: true});
    const stop = mount(host, instance(), {hydrate, report: (_, why) => { throw new Error(why); }});
    check(!writes.takeRecords().length, "no DOM writes during hydration");
    check(title.textContent === 'Ü & "🐍" <b>名</b>' && !title.querySelector("b"), "server data");
    check(document.activeElement === field && field.value === "in progress" &&
          field.selectionStart === 2 && field.selectionEnd === 5, "early edit and selection");
    button.click();
    const updates = writes.takeRecords();
    writes.disconnect();
    check(updates.length === 1 && updates[0].target === count && count.data === "42",
          "one update from the restored count");
    field.dispatchEvent(new KeyboardEvent("keydown", {bubbles: true, key: "Enter"}));
    check(title.textContent === "in progress", "app received the edit made before hydration");
    stop();

    function repair(corrupt, expected) {
        const copy = original.cloneNode(true);
        const live = copy.querySelector("button");
        corrupt(copy.firstChild);
        const issues = [];
        const detach = mount(copy, instance(), {hydrate, report: (path, why) =>
            issues.push(path.join(".") + " " + why)});
        check(issues.length === 1 && issues[0] === expected, "reported " + issues);
        check(copy.isEqualNode(original) && copy.querySelector("button") === live, "local repair");
        live.click();
        check(live.textContent === "42", "repaired button");
        detach();
    }
    repair(root => root.querySelector("input").remove(), "1 missing child");
    repair(root => root.firstChild.after(document.createElement("i")), "1 extra child");
    repair(root => root.lastChild.setAttribute("data-on-click", "wrong"), "2 different attributes");
    repair(root => root.firstChild.firstChild.data = "wrong", "0.0 different text");
    repair(root => root.firstChild.replaceWith(document.createElement("h2")), "0 different node");

    // A different form control can hold a draft for a completely
    // different field. It must not be reused or replayed to this app.
    for (const attr of ["id", "name", "form", "type"]) {
        const copy = original.cloneNode(true);
        const old = copy.querySelector("input");
        const neighbor = copy.querySelector("button");
        old.setAttribute(attr, attr === "type" ? "password" : "old");
        old.value = "unrelated";
        const issues = [];
        const detach = mount(copy, instance(), {hydrate, report: path => issues.push(path)});
        const fresh = copy.querySelector("input");
        check(fresh !== old && fresh.value === "" && copy.querySelector("button") === neighbor,
              "repair only the mismatched field: " + attr);
        check(issues.length === 1 && issues[0].join(".") === "1", "field mismatch reported");
        fresh.dispatchEvent(new KeyboardEvent("keydown", {bubbles: true, key: "Enter"}));
        check(copy.querySelector("h1").textContent === "", "no draft from another field");
        detach();
    }

    const broken = original.cloneNode(true);
    broken.setAttribute("data-ui-state", "null");
    const old = broken.firstChild;
    let rejected = false;
    try { mount(broken, instance(), {hydrate}); } catch (e) {
        rejected = e.message.includes("invalid server state");
    }
    check(rejected && broken.firstChild === old, "invalid snapshot leaves the server view visible");
}

function a_page_keeps_what_only_the_server_could_work_out(page, host, wasm) {
    const text = at => at.querySelector("output").textContent + " " + at.querySelector("button").textContent;
    check(text(page) === "323 cents 0", "the server's page: " + text(page));
    const report = (_, why) => { throw new Error(why); };
    const stop = mount(page, new WebAssembly.Instance(wasm).exports, {hydrate, report});
    page.querySelector("button").click();
    check(text(page) === "323 cents 1", "the app goes on with the server's price: " + text(page));
    stop();
    // Started without the server's page, the app has no price, since its Wasm can't work one out.
    const detach = mount(host, new WebAssembly.Instance(wasm).exports);
    check(text(host) === "ask us 0", "the app without a server: " + text(host));
    detach();
}

function hydrate_joined_text(host, wasm) {
    const button = host.querySelector("button");
    const title = host.querySelector("h1");
    const first = button.firstChild;
    check(!title.firstChild && first.data === "🐍 41", "parser joined adjacent text");
    const app = new WebAssembly.Instance(wasm).exports;
    const stop = mount(host, app, {hydrate, report: (_, why) => { throw new Error(why); }});
    check(title.firstChild.data === "" && first.data === "🐍 ", "text boundaries restored");
    const last = button.lastChild;
    button.click();
    check(button.firstChild === first && last.data === "42" && button.textContent === "🐍 42",
          "patch reached the second text node");
    stop();
}

function initial_edits_follow_input_rules() {
    const root = document.createElement("form");
    root.setAttribute("data-on-input", "edit");
    const text = root.appendChild(document.createElement("input"));
    const multi = root.appendChild(document.createElement("textarea"));
    const secret = root.appendChild(document.createElement("input"));
    secret.type = "password";
    secret.value = "private";
    text.defaultValue = "blue\nberry";
    multi.defaultValue = "blue\r\nberry";
    check(!editedFields(root).length, "normalized defaults are not edits");
    text.setAttribute("data-on-input", "edit");
    multi.setAttribute("data-on-input", "edit");
    check(!editedFields(root).length, "bound defaults are unchanged");
    text.removeAttribute("data-on-input");
    multi.removeAttribute("data-on-input");
    text.value = "";
    multi.value = "tea";
    const edits = editedFields(root);
    check(edits.length === 2 && edits[0] === text && edits[1] === multi, "delegate early edits");

    // A suggestion must not overwrite an edit, but a different control
    // must not receive the old draft even if its DOM node survives.
    const changes = [{value: "suggestion"}, {id: "new"}, {name: "new"}, {form: "new"},
                     {type: "password"}, {"data-on-input": "other"}];
    const fields = changes.map(() => root.appendChild(document.createElement("input")));
    for (const field of fields) field.value = "my draft";
    const host = document.createElement("div");
    host.appendChild(root);
    const memory = new WebAssembly.Memory({initial: 1});
    const bytes = new Uint8Array(memory.buffer);
    const values = [];
    let length;
    const stop = mount(host, {
        memory,
        ui_bytes(n) { length = n; return 0; },
        ui_event() {
            // Skip kind, depth and the single child index.
            values.push(new TextDecoder().decode(bytes.subarray(12, length)));
            const patches = values.length === 1
                ? changes.map((attrs, i) => ["attrs", [3 + i], attrs]) : [];
            return new TextEncoder().encodeInto(JSON.stringify([false, false, patches]), bytes).written;
        },
        ui_stop() {},
    }, {hydrate: editedFields});
    check(values.join("|") === "|tea|my draft" && fields[0].value === "my draft", "pending draft");
    check(fields.slice(1).every(field => field.value === ""), "no draft after rebinding");
    stop();
}

function controlled_profile(host, wasm) {
    const app = new WebAssembly.Instance(wasm).exports;
    let stop = mount(host, app);
    const form = host.firstChild;
    const original = form.cloneNode(true);
    const {name, alerts, plan, region, notes} = form.elements;
    const edit = field => field.dispatchEvent(new Event("input", {bubbles: true}));
    const submit = form => {
        const send = new Event("submit", {bubbles: true, cancelable: true});
        check(!form.dispatchEvent(send), "the form kept the current page");
        return form.querySelector("output").textContent;
    };
    check(!submit(form) && name.getAttribute("aria-invalid") === "true", "missing name");
    const error = document.getElementById(name.getAttribute("aria-describedby"));
    check(error?.textContent === "Enter your name." && error.previousSibling === name.labels[0], "error outside label");
    name.focus();
    name.value = "Ada";
    name.setSelectionRange(1, 2, "backward");
    edit(name);
    check(document.activeElement === name && name.selectionStart === 1 && name.selectionEnd === 2 &&
          name.selectionDirection === "backward" && !error.isConnected, "edit echo and error recovery");
    plan[1].click();
    check(!submit(form) && alerts.hasAttribute("aria-invalid"), "cross-field error");
    alerts.click();
    region.value = "us";
    edit(region);
    notes.value = "One\n<two>";
    edit(notes);
    check(submit(form) === "Ada | true | team | us | One\n<two>", "all five values");

    // A patch during composition must not replace the live draft.
    name.dispatchEvent(new CompositionEvent("compositionstart", {bubbles: true}));
    name.value = "作";
    edit(name);
    form.querySelector("[type=button]").click();
    check(name.value === "作" && !notes.value && region.value === "eu" &&
          !alerts.checked && plan[0].checked, "reset dirty controls except the active composition");
    name.value = "作者";
    name.dispatchEvent(new CompositionEvent("compositionend", {bubbles: true}));
    check(submit(form) === "作者 | false | personal | eu | ", "commit final composition");
    stop();

    // Use the same initial Wasm frame as the client view. Hydrate a
    // pre-edited server tree, including a choice that moved or disappeared.
    const client = {...app, ui_seed: () => 0, ui_hydrate: app.ui_start};
    host.setAttribute("data-ui-state", "");
    for (const change of ["same", "renamed", "removed", "moved"]) {
        const page = host.appendChild(original.cloneNode(true));
        const {name, alerts, plan, region, notes} = page.elements;
        if (change === "removed" || change === "moved") {
            // An extra server option will be removed during reconciliation.
            const label = plan[1].parentNode;
            label.after(label.cloneNode(true));
            region.appendChild(region.options[1].cloneNode(true));
        }
        if (change !== "same") {
            notes.setAttribute("data-on-input", "old:notes");
            const index = change === "removed" ? 2 : 1;
            plan[index].value = region.options[index].value = "retired";
        }
        name.value = "Early";
        alerts.checked = true;
        plan[plan.length - 1].checked = true;
        region.selectedIndex = region.length - 1;
        notes.value = "Draft";
        check(editedFields(host).length === 5, "one edit per early control");
        stop = mount(host, client, {hydrate, report() {}});
        const kept = change === "same" || change === "moved";
        const expected = ["Early", true, kept ? "team" : "personal", kept ? "us" : "eu",
                          change === "same" ? "Draft" : ""];
        check(submit(page) === expected.join(" | "), "early edits: " + change);
        stop();
    }
    host.removeAttribute("data-ui-state");

    // Refusing an edit may produce no patches. Restore the signal value,
    // including the other radio implicitly unchecked by a browser click.
    const memory = new WebAssembly.Memory({initial: 1});
    const bytes = new Uint8Array(memory.buffer);
    const put = data => new TextEncoder().encodeInto(JSON.stringify(data), bytes).written;
    const attrs = {"data-ui-field": "", "data-on-input": "edit"};
    const radio = {...attrs, type: "radio", name: "group"};
    stop = mount(host, {
        memory, ui_bytes: () => 0, ui_stop() {},
        ui_start: () => put(["form", {}, [
            ["input", {...attrs, value: "old"}, []],
            ["input", {...attrs, type: "checkbox"}, []],
            ["input", {...radio, checked: ""}, []], ["input", radio, []],
            ["select", attrs, [["option", {selected: ""}, ["A"]], ["option", {}, ["B"]]]],
            ["textarea", attrs, ["old"]],
        ]]),
        ui_event: () => put([false, false, []]),
    });
    const [text, box, a, b, select, area] = host.firstChild.elements;
    for (const field of [text, select, area]) {
        field.value = "B";
        edit(field);
    }
    box.click();
    b.click();
    check(text.value === "old" && !box.checked && a.checked && !b.checked &&
          select.value === "A" && area.value === "old", "refused edits restored");
    stop();
}

// Issue #351: an app uses a third-party custom element and its custom event,
// and is itself exported as a custom element that plain HTML uses.
async function custom_elements_in_and_out(wasm) {
    // A third-party element whose event neither bubbles nor leaves a shadow root.
    customElements.define("x-dial", class extends HTMLElement {
        turn(value) {
            this.dispatchEvent(new CustomEvent("dial-change", {detail: {value}}));
        }
    });
    const instances = [];
    define("rattle-dial", () => {
        const app = new WebAssembly.Instance(wasm).exports;
        instances.push(app);
        return app;
    }, {attributes: ["value"]});
    const holder = document.createElement("section");
    holder.innerHTML = '<rattle-dial value="3"></rattle-dial><rattle-dial></rattle-dial>';
    const [first, second] = holder.querySelectorAll("rattle-dial");
    const started = [first, second].map(el => new Promise(done => el.addEventListener("ui-ready", done, {once: true})));
    document.body.append(holder);
    await Promise.all(started);
    const inside = el => [el.shadowRoot.querySelector("x-dial"), el.shadowRoot.querySelector("output")];
    const [dial, output] = inside(first);
    check(output.textContent === "3" && dial.getAttribute("value") === "3", "attribute reached the app");
    check(inside(second)[1].textContent === "0", "each element has its own app");

    const got = [];
    holder.addEventListener("value-change", event => got.push([event.target, event.detail.value]));
    dial.turn(7);
    check(output.textContent === "7" && dial.getAttribute("value") === "7", "custom event reached the app");
    check(got.length === 1 && got[0][0] === first && got[0][1] === 7, "app emitted out of its element");
    check(inside(second)[1].textContent === "0", "the other app did not see it");

    first.setAttribute("value", "9");
    check(output.textContent === "9" && got.length === 1, "attribute change, nothing emitted");
    first.removeAttribute("value");
    check(output.textContent === "0", "a removed attribute arrives as null");

    holder.prepend(second); // A move keeps the app and its state.
    await Promise.resolve();
    const [otherDial, otherOutput] = inside(second);
    otherDial.turn(4);
    check(otherOutput.textContent === "4" && got.at(-1)[0] === second, "moved element still runs");

    first.remove();
    await Promise.resolve();
    check(!instances[0].ui_bytes(1) && instances[1].ui_bytes(1), "removing an element stops only its app");

    // Issue #1714: a failed load says ui-error, and a later connect tries again.
    const flakyAttempts = [];
    const loadError = new Error("the module did not load");
    let failNext = true;
    define("rattle-flaky", async () => {
        flakyAttempts.push(failNext ? "failed" : "loaded");
        if (failNext) {
            failNext = false;
            throw loadError;
        }
        return new WebAssembly.Instance(wasm).exports;
    });
    const waitFor = (target, type, message) => new Promise((done, fail) => {
        const timer = setTimeout(() => {
            target.removeEventListener(type, listener);
            fail(new Error(message));
        }, 1000);
        function listener(event) {
            clearTimeout(timer);
            done(event);
        }
        target.addEventListener(type, listener, {once: true});
    });
    const flaky = document.createElement("rattle-flaky");
    const flakyHolder = document.createElement("section");
    flakyHolder.append(flaky);
    let flakyErrors = 0, flakyReady = 0, flakyDetail;
    flaky.addEventListener("ui-error", event => {
        flakyErrors++;
        flakyDetail = event.detail;
    });
    flaky.addEventListener("ui-ready", () => flakyReady++);
    const failed = waitFor(flaky, "ui-error", "no ui-error after a failed load");
    document.body.append(flakyHolder);
    await failed;
    check(flakyDetail === loadError &&
          flakyErrors === 1 && flakyReady === 0 && flakyAttempts.join(",") === "failed" &&
          !flaky.shadowRoot.firstElementChild,
          "a failed load says ui-error once and leaves the element empty");
    flakyHolder.remove();
    const loaded = waitFor(flaky, "ui-ready", "no ui-ready after a later connect");
    document.body.append(flakyHolder);
    await loaded;
    check(flakyErrors === 1 && flakyReady === 1 && flakyAttempts.join(",") === "failed,loaded" &&
          flaky.shadowRoot.firstElementChild, "a later connect retries after ui-error");
    flakyHolder.remove();
    await Promise.resolve();
    holder.remove();
}

async function scripts_talk_both_ways(wasm) {
    const host = document.createElement("section");
    document.body.append(host);
    const unmount = mount(host, new WebAssembly.Instance(wasm).exports);
    const log = () => Array.from(host.querySelectorAll("li"), li => li.textContent);
    const settled = async count => {
        // Every step is a microtask: no timer, so the page is still loading.
        for (let i = 0; i < 1000 && log().length < count; i++) await Promise.resolve();
    };
    host.querySelector("#ask").click();
    check(log().length === 0, "a snippet waits until the event is handled");
    await settled(1);
    check(JSON.stringify(log()) === JSON.stringify(['sum {"result":42}']), "a snippet's value came back: " + log());
    host.querySelector("#count").click();
    await settled(5);
    check(JSON.stringify(log().slice(1)) === JSON.stringify([
        'count {"message":1}', 'count {"message":2}', 'count {"message":3}', 'count {"result":"thanks"}',
    ]), "three messages, the app's reply, then the result: " + log());
    host.querySelector("#fail").click();
    await settled(6);
    check(log()[5] === 'sum {"error":"nope"}', "a snippet that throws says why: " + log());
    host.querySelector("#again").click();
    await settled(11);
    const again = log().slice(6);
    check(again.length === 5 && again.includes('count {"result":"early"}') && again.at(-1) === 'count {"result":"thanks"}',
        "a channel's newer snippet keeps it when the older one ends: " + again);
    unmount();
    host.remove();
}

// A snippet that a newer one replaced on its channel cannot dispatch its
// late answer as if it belonged to the new one.
async function a_replaced_snippet_cannot_dispatch(host) {
    const memory = new WebAssembly.Memory({initial: 1});
    const bytes = new Uint8Array(memory.buffer);
    const put = value => new TextEncoder().encodeInto(JSON.stringify(value), bytes).written;
    const stop = mount(host, {
        memory,
        ui_bytes: () => 0,
        ui_start: () => put(["div", {"data-on-click": "go"}, []]),
        ui_event: () => put([false, false, [], [], [
            ["run", "late", "await new Promise(done => setTimeout(done, 10)); channel.send('old'); return 'old';"],
            ["run", "late", "return 'new';"],
        ]]),
        ui_stop() {},
    });
    const root = host.firstElementChild;
    const got = [];
    root.addEventListener("late", event => got.push(event.detail));
    root.click();
    await new Promise(done => setTimeout(done, 30));
    check(JSON.stringify(got) === JSON.stringify([{result: "new"}]),
        "only the current snippet answered: " + JSON.stringify(got));
    stop();
    host.replaceChildren();
}

// What a component logs reaches the console once, source and message as
// %s arguments, or the `log` option when the page gives one.
function logs_reach_the_console(host, wasm) {
    const seen = [];
    const saved = {debug: console.debug, warn: console.warn};
    console.debug = (...args) => seen.push(["debug", ...args]);
    console.warn = (...args) => seen.push(["warn", ...args]);
    try {
        const stop = mount(host, new WebAssembly.Instance(wasm).exports);
        host.querySelector("button").click();
        stop();
    } finally {
        Object.assign(console, saved);
    }
    check(JSON.stringify(seen) === JSON.stringify([
        ["debug", "%s: %s", "view", "shown 0"],
        ["warn", "%s: %s", "chatty", "count %c1"],
        ["debug", "%s: %s", "view", "shown 1"],
    ]), "console got " + JSON.stringify(seen));

    const records = [];
    const stop = mount(host, new WebAssembly.Instance(wasm).exports, {log: (...r) => records.push(r)});
    host.querySelector("button").click();
    host.querySelector("button").click();
    stop();
    check(JSON.stringify(records) === JSON.stringify([
        ["debug", "view", "shown 0"],
        ["warn", "chatty", "count %c1"], ["debug", "view", "shown 1"],
        ["warn", "chatty", "count %c2"], ["debug", "view", "shown 2"],
    ]), "log option got " + JSON.stringify(records));
}

// ui_web::js: a fetch the app awaits, a page timer that calls back into
// it, and a call with JSON arguments, each answer read on the Rust side.
// Chrome without a window shows no notification and asks nobody, so stand-ins
// take the browser's part. They have the shapes of the real objects.
async function notifications_and_places_reach_the_app(wasm) {
    const real = globalThis.Notification;
    const notes = [];
    class Note {
        static permission = "default";
        static async requestPermission() { return Note.permission = "granted"; }
        constructor(title, options) {
            Object.assign(this, {title, options});
            notes.push(this);
        }
        close() { this.onclose(); }
    }
    const watches = new Map();
    let asked, next = 1;
    // As in a browser, the fields are getters that JSON does not see.
    const place = latitude => ({
        coords: Object.create({latitude, longitude: 5, accuracy: 1, altitude: null, heading: NaN, speed: null}),
        timestamp: 9,
    });
    const geolocation = {
        getCurrentPosition(done, fail, options) { asked = {done, fail, options}; },
        watchPosition(done, fail) { watches.set(next, {done, fail}); return next++; },
        clearWatch(id) { watches.delete(id); },
    };
    Object.defineProperty(navigator, "geolocation", {value: geolocation, configurable: true});
    const host = document.createElement("section");
    document.body.append(host);
    const unmount = mount(host, new WebAssembly.Instance(wasm).exports);
    const log = () => Array.from(host.querySelectorAll("li"), li => li.textContent);
    let seen = 0;
    const press = async name => {
        host.querySelector("#" + name).click();
        await new Promise(done => setTimeout(done, 5));
    };
    const says = async (line, message) => {
        for (let i = 0; i < 200 && log().length <= seen; i++) await new Promise(done => setTimeout(done, 5));
        check(log()[seen++] === line, message + ": " + log());
    };
    try {
        globalThis.Notification = undefined;
        await press("ask");
        await says("Permission(Unsupported)", "a browser without notifications says so");
        await press("show");
        await says("Permission(Unsupported)", "and shows none");
        globalThis.Notification = Note;
        await press("show");
        await says("Permission(NotAsked)", "nothing is shown before the person agrees");
        check(!notes.length, "no notification was made");
        await press("ask");
        await says("Permission(Granted)", "the person's answer reaches the app");
        await press("show");
        const [note] = notes;
        check(note.title === "Tea is ready" && JSON.stringify(note.options) === '{"body":"It has steeped for 3 minutes."}', "the notification has its text");
        note.onshow();
        await says("Shown", "it was shown");
        note.onclick();
        await says("Clicked", "a click on it reaches the app");
        await press("close");
        await says("Closed", "the app takes it away");
        await press("show");
        notes[1].onerror();
        await says('Failed("the system did not show it")', "a failure reaches the app");

        await press("locate");
        check(asked.options.timeout === 5000 && asked.options.maximumAge === 0, "the options reach the browser");
        asked.done(place(52));
        await says("At 52 5", "the place reaches the app");
        await press("locate");
        asked.fail({code: 3});
        await says("TimedOut", "and so does the lack of one");
        await press("watch");
        watches.get(1).done(place(1));
        await says("At 1 5", "a watch sends a place");
        watches.get(1).fail({code: 2});
        await says("Unavailable", "goes on when there is none");
        watches.get(1).done(place(2));
        await says("At 2 5", "and sends the next");
        await press("stop");
        await says("Stopped", "until the app stops it");
        check(!watches.size, "the device stops measuring");
        await press("watch");
        watches.get(2).fail({code: 1});
        await says("Denied", "a refusal ends a watch");
        check(!watches.size, "and the measuring");
        await press("watch");
        await press("watch");
        check(watches.size === 1 && watches.has(4), "a new watch takes the place of the old one");
        unmount();
        check(!watches.size, "the end of the app ends its watch");
        check(log().length === 0, "and its view");
    } finally {
        globalThis.Notification = real;
        delete navigator.geolocation;
        host.remove();
    }
}

async function rust_calls_javascript_and_hears_back(wasm) {
    const host = document.createElement("section");
    document.body.append(host);
    const unmount = mount(host, new WebAssembly.Instance(wasm).exports);
    const log = () => Array.from(host.querySelectorAll("li"), li => li.textContent);
    const settled = async count => {
        for (let i = 0; i < 200 && log().length < count; i++) await new Promise(done => setTimeout(done, 5));
    };
    host.querySelector("#load").click();
    check(log().length === 0, "a fetch starts after the event is handled");
    await settled(1);
    check(log()[0] === "load 200 hello there", "the fetch came back as a response: " + log());
    host.querySelector("#tick").click();
    await settled(5);
    check(JSON.stringify(log().slice(1)) === JSON.stringify([
        "tick message 1", "tick message 2", "tick message 3", "tick done 3",
    ]), "the timer called back three times, then ended: " + log());
    host.querySelector("#max").click();
    await settled(6);
    check(log()[5] === "max done 5", "Math.max got the JSON arguments: " + log());
    host.querySelector("#missing").click();
    await settled(7);
    check(log()[6] === "max failed Cannot", "a missing function fails with its reason: " + log());
    unmount();
    host.remove();

    // A tick waiting on its timer is cleared when the app is unmounted.
    const tickHost = document.createElement("section");
    document.body.append(tickHost);
    const realSetTimeout = globalThis.setTimeout;
    const realClearTimeout = globalThis.clearTimeout;
    const waiting = new Map();
    let nextTimer = 1;
    globalThis.setTimeout = (fn, ms, ...args) => {
        const id = nextTimer++;
        const timer = realSetTimeout(() => {
            waiting.delete(id);
            fn(...args);
        }, ms);
        waiting.set(id, timer);
        return id;
    };
    globalThis.clearTimeout = (id) => {
        const timer = waiting.get(id);
        if (timer !== undefined) {
            waiting.delete(id);
            realClearTimeout(timer);
        } else {
            realClearTimeout(id);
        }
    };
    try {
        const stopTicks = mount(tickHost, new WebAssembly.Instance(wasm).exports);
        tickHost.querySelector("#tick").click();
        for (let i = 0; i < 10 && waiting.size === 0; i++) await Promise.resolve();
        check(waiting.size === 1, "the tick snippet scheduled one timer: " + waiting.size);
        stopTicks();
        check(waiting.size === 0, "unmount cleared the waiting tick timer");
        await new Promise(done => realSetTimeout(done, 30));
        check(waiting.size === 0, "a timer came back after unmount");
    } finally {
        globalThis.setTimeout = realSetTimeout;
        globalThis.clearTimeout = realClearTimeout;
        tickHost.remove();
    }
}

// Every standard event reaches the app with its typed data: the example
// logs each one as Rust prints it, for the field and the form around it.
async function every_standard_event_reaches_the_app(wasm) {
    const host = document.createElement("section");
    document.body.append(host);
    const unmount = mount(host, new WebAssembly.Instance(wasm).exports);
    const log = () => Array.from(host.querySelectorAll("li"), li => li.textContent);
    const field = host.querySelector("input");
    const paragraph = host.querySelector("p");
    field.value = "hé🦊llo";
    field.setSelectionRange(1, 4); // UTF-16 units; the app gets characters.
    Object.assign(field, {currentTime: 1.5, duration: Infinity, volume: 0.5, playbackRate: 2, muted: true, paused: false});
    for (const [name, value] of [["scrollTop", 12], ["scrollLeft", 3]]) Object.defineProperty(field, name, {value});

    const mods = "modifiers: Modifiers { shift: false, ctrl: true, alt: false, meta: false }";
    const place = {clientX: 1, clientY: 2, ctrlKey: true};
    const carried = new DataTransfer();
    carried.setData("text/plain", "hi");
    carried.items.add(new File(["1234567"], "a.txt", {type: "text/csv", lastModified: 5}));
    const file = 'FileInfo { id: 1, name: "a.txt", size: 7, mime: "text/csv", modified_ms: Some(5) }';
    const finger = new Touch({identifier: 4, target: field, clientX: 1, clientY: 2, radiusX: 3, radiusY: 5, force: 0.5});
    const point = "TouchPoint { id: 4, x: 1.0, y: 2.0, radius_x: 3.0, radius_y: 5.0, force: 0.5 }";
    // Each family: how the page makes the event, and what the app prints.
    // `-` does not bubble, and `^` is the form's own: a browser stops one
    // that comes from a field.
    const table = [
        ["click:", (t, o) => new MouseEvent(t, {...o, ...place}), () => "Click { x: 1, y: 2 }"],
        ["input:", (t, o) => new InputEvent(t, o), () => 'Input { value: "hé🦊llo" }'],
        ["^submit:", (t, o) => new Event(t, o), () => "Submit"],
        ["keydown:", (t, o) => new KeyboardEvent(t, {...o, key: "É"}), () => 'KeyDown { key: "É" }'],
        ["pointerdown:Down pointerup:Up pointermove:Move pointerover:Over pointerout:Out -pointerenter:Enter -pointerleave:Leave pointercancel:Cancel gotpointercapture:GotCapture lostpointercapture:LostCapture",
            (t, o) => new PointerEvent(t, {...o, ...place, pointerId: 9, pointerType: "pen", isPrimary: true, buttons: 1, pressure: 0.25, width: 3, height: 4}),
            kind => `Pointer(${kind}, Pointer { id: 9, kind: Pen, primary: true, x: 1.0, y: 2.0, buttons: 1, pressure: 0.25, width: 3.0, height: 4.0, ${mods} })`],
        ["dblclick:DoubleClick auxclick:AuxClick contextmenu:ContextMenu mousedown:Down mouseup:Up mousemove:Move mouseover:Over mouseout:Out -mouseenter:Enter -mouseleave:Leave",
            (t, o) => new MouseEvent(t, {...o, ...place, button: 2, buttons: 2}),
            // Chrome gives a button only where one was pressed or let go.
            kind => `Mouse(${kind}, Mouse { x: 1.0, y: 2.0, button: ${/Move|Over|Out|Enter|Leave/.test(kind) ? 0 : 2}, buttons: 2, ${mods} })`],
        ["touchstart:Start touchmove:Move touchend:End touchcancel:Cancel",
            (t, o) => new TouchEvent(t, {...o, ctrlKey: true, touches: [], changedTouches: [finger]}),
            kind => `Touch(${kind}, Touch { touches: [], changed: [${point}], ${mods} })`],
        ["wheel:", (t, o) => new WheelEvent(t, {...o, ...place, deltaX: 1, deltaY: -2.5, deltaMode: 1}),
            () => `Wheel(Wheel { dx: 1.0, dy: -2.5, dz: 0.0, mode: Line, x: 1.0, y: 2.0, ${mods} })`],
        ["keyup:Up", (t, o) => new KeyboardEvent(t, {...o, key: "É", code: "KeyE", ctrlKey: true, isComposing: true}),
            kind => `Key(${kind}, Key { key: "É", code: "KeyE", repeat: false, composing: true, ${mods} })`],
        ["-focus:Focus -blur:Blur focusin:In focusout:Out", (t, o) => new FocusEvent(t, o), kind => `Focus(${kind})`],
        ["copy:Copy cut:Cut", (t, o) => new ClipboardEvent(t, o), kind => `Clipboard(${kind}, Clipboard { text: Some("é🦊") })`],
        ["paste:Paste", (t, o) => new ClipboardEvent(t, {...o, clipboardData: carried}),
            kind => `Clipboard(${kind}, Clipboard { text: Some("hi") })`],
        ["dragstart:Start drag:Drag dragend:End dragenter:Enter dragover:Over dragleave:Leave drop:Drop",
            (t, o) => new DragEvent(t, {...o, ...place, dataTransfer: carried}),
            kind => `Drag(${kind}, Drag { x: 1.0, y: 2.0, transfer: Transfer { items: [("text/plain", "hi")], files: [${file}], allowed: [] }, ${mods} })`],
        ["-play:Play -playing:Playing -pause:Pause -ended:Ended -timeupdate:TimeUpdate -durationchange:DurationChange -volumechange:VolumeChange -ratechange:RateChange -seeking:Seeking -seeked:Seeked -waiting:Waiting -canplay:CanPlay -canplaythrough:CanPlayThrough -loadstart:LoadStart -loadeddata:LoadedData -loadedmetadata:LoadedMetadata -progress:Progress -stalled:Stalled -suspend:Suspend -emptied:Emptied -abort:Abort -error:Error",
            (t, o) => new Event(t, o),
            kind => `Media(${kind}, Media { current_time: 1.5, duration: inf, volume: 0.5, rate: 2.0, muted: true, paused: false, ended: false })`],
        ["animationstart:Start animationend:End animationiteration:Iteration animationcancel:Cancel",
            (t, o) => new AnimationEvent(t, {...o, animationName: "spin", elapsedTime: 0.5, pseudoElement: "::before"}),
            kind => `Animation(${kind}, Animation { name: "spin", elapsed: 0.5, pseudo: "::before" })`],
        ["transitionrun:Run transitionstart:Start transitionend:End transitioncancel:Cancel",
            (t, o) => new TransitionEvent(t, {...o, propertyName: "opacity", elapsedTime: 0.5}),
            kind => `Transition(${kind}, Transition { property: "opacity", elapsed: 0.5, pseudo: "" })`],
        ["-scroll:Scroll -scrollend:End", (t, o) => new Event(t, o),
            kind => `Scroll(${kind}, ScrollPosition { top: 12.0, left: 3.0 })`],
        ["selectstart:Start select:Select selectionchange:Change", (t, o) => new Event(t, o),
            kind => `Selection(${kind}, Selection { start: 1, end: 3, text: "é🦊" })`],
        ["change:Change beforeinput:BeforeInput -invalid:Invalid", (t, o) => new Event(t, o),
            kind => `Form(${kind}, Form { value: "hé🦊llo", files: [] })`],
        ["^reset:Reset", (t, o) => new Event(t, o), kind => `Form(${kind}, Form { value: "", files: [] })`],
    ];
    const sent = [];
    for (const [names, make, print] of table) {
        for (const pair of names.split(" ")) {
            const bubbles = !pair.startsWith("-");
            const [type, kind] = pair.replace(/^[-^]/, "").split(":");
            const own = pair.startsWith("^");
            sent.push(type);
            const before = log().length;
            const event = make(type, {bubbles, cancelable: true});
            (own ? field.form : field).dispatchEvent(event);
            const want = (own ? ["form "] : bubbles ? ["field ", "form "] : ["field "]).map(who => who + print(kind));
            check(JSON.stringify(log().slice(before)) === JSON.stringify(want), type + " arrived as " + log().slice(before));
            check(event.defaultPrevented === (type === "wheel"), type + ": only the wheel's default is prevented");
        }
    }
    const listened = field.getAttributeNames().map(name => name.replace("data-on-", ""));
    check(listened.length === 83 && listened.sort().join() === sent.sort().join(), "the table has every name once");

    // An event a script made with no data still arrives.
    const last = () => log().at(-1);
    field.dispatchEvent(new Event("pointerdown"));
    check(last().includes("Pointer { id: 0, kind: Mouse, primary: false, x: 0.0"), "a bare event is all zeros: " + last());
    // A component's own event keeps its detail, whatever its name.
    field.dispatchEvent(new CustomEvent("change", {detail: {a: 1}}));
    check(last() === 'form Custom { name: "change", detail: "{\\"a\\":1}" }', "a custom change is custom: " + last());
    // The elements inside hear an event that bubbles before the app does.
    let earlier = -1;
    const count = log().length;
    field.addEventListener("mousedown", () => earlier = log().length, {once: true});
    field.dispatchEvent(new MouseEvent("mousedown", {bubbles: true}));
    check(earlier === count && log().length === count + 2, "the field's own listener ran first");
    // Selecting text starts at the text itself.
    paragraph.firstChild.dispatchEvent(new Event("selectstart", {bubbles: true}));
    check(last().startsWith("form Selection(Start"), "a text node's event: " + last());
    // Only the document hears of a selection outside a field.
    field.blur();
    document.getSelection().selectAllChildren(paragraph);
    const wanted = 'form Selection(Change, Selection { start: 0, end: 10, text: "some words" })';
    for (let i = 0; i < 200 && !log().includes(wanted); i++) await new Promise(done => setTimeout(done, 5));
    check(log().includes(wanted), "the page's selection arrived: " + last());
    document.getSelection().removeAllRanges();
    unmount();
    host.remove();
}

async function fingers_make_gestures(wasm) {
    const host = document.createElement("section");
    document.body.append(host);
    const unmount = mount(host, new WebAssembly.Instance(wasm).exports);
    const pad = host.querySelector("p");
    const [one, two] = host.querySelectorAll("button");
    const wait = ms => new Promise(done => setTimeout(done, ms));
    let seen = 0;
    const news = () => {
        const all = Array.from(host.querySelectorAll("li"), li => li.textContent);
        return all.slice(seen, seen = all.length).join("; ");
    };
    const send = (target, type, x = 0, y = 0, pointerId = 1, pointerType = "touch") =>
        target.dispatchEvent(new PointerEvent("pointer" + type, {bubbles: true, clientX: x, clientY: y, pointerId, pointerType}));
    const tap = (target, kind) => {
        send(target, "down", 3, 4, 1, kind);
        send(target, "up", 3, 4, 1, kind);
    };

    tap(pad);
    check(news() === "pad Tap at 3,4", "a tap");
    tap(pad, "pen");
    check(news() === "pad Tap at 3,4; pad DoubleTap at 3,4", "a double tap, by pen");
    tap(pad, "mouse");
    check(news() === "", "a mouse makes no gesture");
    // Two keys pressed in a row, and one pressed twice.
    tap(one);
    tap(two);
    tap(two);
    check(news() === "one Tap at 3,4; two Tap at 3,4; two Tap at 3,4; two DoubleTap at 3,4", "keys");

    // The finger lifts over something else. The element it touched hears.
    send(pad, "down", 100, 100);
    send(document.body, "move", 60, 100);
    send(document.body, "up", 40, 100);
    check(news() === "pad Swipe Left; outside Swipe Left", "a swipe, which bubbles");

    send(pad, "down", 0, 0, 1);
    send(one, "down", 100, 0, 2);
    send(one, "move", 200, 0, 2);
    send(one, "cancel", 0, 0, 2);
    send(pad, "up", 0, 0, 1);
    check(news() === "pad Pinch x2 ended=false; pad Pinch x2 ended=true", "a pinch that is taken over");

    send(pad, "down", 5, 6);
    await wait(600);
    check(news() === "pad LongPress at 5,6", "a press is heard while the finger is down");
    send(pad, "up", 5, 6);
    check(news() === "", "and is no tap");

    // The press removes what was pressed, and the finger is still down.
    const note = host.querySelector("aside");
    send(note, "down");
    await wait(600);
    check(news() === "note LongPress at 0,0" && !note.isConnected, "the note went");
    send(document.body, "up");
    tap(pad);
    check(news() === "pad Tap at 3,4", "the next touch counts");

    // Nothing is sent for a touch no gesture listener is asked about.
    send(host.querySelector("ol"), "down");
    send(host.querySelector("ol"), "up");
    send(pad, "down");
    unmount();
    await wait(600);
    send(document.body, "up");
    check(host.childNodes.length === 0, "a stopped app hears no more");
    host.remove();
}

// The browser's list is there for the first frame, and a change of it
// reaches the running app. The lists stand in for the browser's setting.
function the_app_speaks_the_browsers_languages(wasm) {
    const host = document.createElement("section");
    document.body.append(host);
    const speak = list => Object.defineProperty(navigator, "languages", {value: list, configurable: true});
    const shown = () => host.firstElementChild.lang + " " + host.textContent;
    try {
        for (const [list, expected] of [
            [["fr", "pl-PL", "en"], "pl Dzień dobry"], [["de-AT"], "de Guten Morgen"], [[], "en Good morning"],
        ]) {
            speak(list);
            const stop = mount(host, new WebAssembly.Instance(wasm).exports);
            check(shown() === expected, "the first frame for " + list + ": " + shown());
            stop();
        }
        speak(["en"]);
        const stop = mount(host, new WebAssembly.Instance(wasm).exports);
        const paragraph = host.firstElementChild;
        speak(["de", "en"]);
        check(shown() === "en Good morning", "nothing changes before the browser says so: " + shown());
        window.dispatchEvent(new Event("languagechange"));
        check(shown() === "de Guten Morgen", "the app followed the change: " + shown());
        check(host.firstElementChild === paragraph, "the change kept the element");
        stop();
        window.dispatchEvent(new Event("languagechange"));
        check(host.childNodes.length === 0, "a stopped app hears nothing");
    } finally {
        delete navigator.languages;
        host.remove();
    }
}

// The page wakes the app for each tick, and lets it sleep when no timer runs.
// The stopwatch ticks every 100 ms while its hand is on the page.
async function timers_tick_and_stop(wasm) {
    const host = document.createElement("section");
    document.body.append(host);
    const wait = ms => new Promise(done => setTimeout(done, ms));
    const exports = new WebAssembly.Instance(wasm).exports;
    let calls = 0;
    const stop = mount(host, {...exports, ui_event: () => (calls++, exports.ui_event())});
    const ticks = () => Number(host.querySelector("output").textContent);
    const press = () => host.querySelector("button").click();
    const face = () => host.querySelector("p").textContent;
    check(ticks() === 0 && face() === "running", "the first frame");
    await wait(550);
    check(ticks() >= 2 && ticks() <= 5, "it ticks by itself: " + ticks());

    press();
    const [shown, asked] = [ticks(), calls];
    check(face() === "stopped", "the hand is gone");
    await wait(450);
    check(ticks() === shown && calls === asked, "nothing runs and nothing wakes the app: " + (calls - asked));

    // The time without a timer does not count towards the first tick.
    press();
    check(face() === "running" && ticks() === shown, "started again");
    await wait(50);
    check(ticks() === shown, "no tick is early: " + (ticks() - shown));
    await wait(400);
    check(ticks() > shown && ticks() <= shown + 4, "it ticks again: " + (ticks() - shown));

    stop();
    const last = calls;
    await wait(250);
    check(calls === last && host.childNodes.length === 0, "a stopped app is not woken");
    host.remove();
}

async function a_waiting_handler_leaves_the_page_live(wasm) {
    const host = document.createElement("section");
    document.body.append(host);
    let unmount = mount(host, new WebAssembly.Instance(wasm).exports);
    const status = () => host.querySelector("output").textContent;
    const click = n => host.querySelectorAll("button")[n].click();
    const settled = async was => {
        for (let i = 0; i < 200 && status() === was; i++) await new Promise(done => setTimeout(done, 5));
    };
    let answer, refuse;
    globalThis.laterUrl = () => new Promise((pass, fail) => { answer = pass; refuse = fail; });
    const asked = async () => {
        answer = null;
        for (let i = 0; i < 200 && !answer; i++) await new Promise(done => setTimeout(done, 5));
        check(answer, "the page was not asked for a URL");
    };
    click(0);
    check(status() === "loading", "the wait is not shown: " + status());
    await asked();
    click(1);
    check(host.textContent.includes("Count 1") && status() === "loading", "an event during the wait: " + host.textContent);
    answer("data:text/plain,hello%20later");
    await settled("loading");
    check(status() === "200 hello later", "two awaits in a row: " + status());
    click(0);
    await asked();
    refuse(new Error("no luck"));
    await settled("loading");
    check(status() === 'Failed("no luck")', "a rejected promise: " + status());
    // An answer after the app is gone reaches nothing, its successor included.
    click(0);
    await asked();
    unmount();
    unmount = mount(host, new WebAssembly.Instance(wasm).exports);
    answer("data:text/plain,stale");
    await new Promise(done => setTimeout(done, 20));
    check(status() === "", "a late answer arrived: " + status());
    unmount();
    delete globalThis.laterUrl;
    host.remove();
}
