// The page.js of examples/islands.rs in test_islands.py: it runs each test
// below with the loader from the folder that `?code=` names, posts what
// failed, and goes on to the folder that the answer names.
const code = new URLSearchParams(location.search).get("code");
const {islands} = await import(`/${code}/islands.js`);

function check(ok, message) {
    if (!ok) throw new Error(message);
}

const requests = async () => (await fetch("/requests")).json();
const served = document.querySelector("[data-ui-island]");
const original = served.outerHTML;

// Copies of the served island in a part of the page of their own.
function copies(count) {
    const part = document.createElement("section");
    part.innerHTML = original.repeat(count);
    document.body.append(part);
    return [part, ...part.children];
}

// Starts the islands of `root` and waits until each one said how it went.
async function settled(root, options = {}) {
    const said = [];
    let done;
    const all = new Promise(resolve => { done = resolve; });
    const expected = root.querySelectorAll("[data-ui-island]").length;
    const note = (host, how) => {
        said.push([host, how]);
        if (said.length === expected) done();
    };
    const stop = islands(root, {
        files: ["islands.wasm", "again.wasm", "odd.wasm", "text.wasm", "gone.wasm", "moved.wasm"],
        report: (_, why) => { throw new Error("repaired: " + why); },
        onReady: (name, host) => note(host, "ready " + name),
        onError: (name, error, host) => note(host, String(error.message)),
        ...options,
    });
    await all;
    return {stop, how: host => said.find(([at]) => at === host)?.[1]};
}

function counts(host, from) {
    const count = host.querySelector("span");
    check(count.textContent === String(from), `the count is ${count.textContent}, not ${from}`);
    host.querySelector("button").click();
    check(count.textContent === String(from + 1), "a click did not count");
}

const tests = {
    async the_served_page_runs_its_one_island() {
        const label = JSON.parse(served.getAttribute("data-ui-state"))[0];
        check(label.includes("</script><script>") && window.broken === undefined, "the label ran as a script");
        check(served.querySelector("button").textContent === label + ": 41", "the server's view");
        const sections = Array.from(document.querySelectorAll("main > section"));
        const before = sections.map(section => section.outerHTML);
        check(sections.length === 10, "ten static sections, not " + sections.length);
        const writes = new MutationObserver(() => {});
        writes.observe(document.querySelector("main"), {subtree: true, childList: true, attributes: true, characterData: true});
        // With the files that islands() loads by default.
        const {stop, how} = await settled(document, {files: undefined});
        check(how(served) === "ready counter", how(served));
        check(!writes.takeRecords().length, "the start wrote to the page");
        writes.disconnect();
        counts(served, 41);
        check(served.querySelector("button").textContent === label + ": 42", "the label after a click");
        check(sections.every((section, i) => section.outerHTML === before[i]), "a static section changed");
        check(window.broken === undefined, "the label ran as a script");
        stop();
    },

    async a_page_of_islands_registers_no_lazy_tag() {
        const [part, host] = copies(1);
        const {stop, how} = await settled(part);
        check(how(host) === "ready counter", how(host));
        check(customElements.get("ui-lazy") === undefined, "ui-lazy is registered");
        stop();
    },

    async two_of_a_kind_share_the_file_and_no_state() {
        const [part, first, second] = copies(2);
        const {stop} = await settled(part);
        counts(first, 41);
        counts(first, 42);
        counts(second, 41);
        const got = (await requests()).filter(path => path === `/${code}/islands.wasm`).length;
        check(got === 1, `islands.wasm was fetched ${got} times`);
        stop();
    },

    async an_island_that_fails_keeps_its_html_and_the_next_one_runs() {
        const state = JSON.parse(served.getAttribute("data-ui-state"));
        for (const [attribute, value, why] of [
            ["data-ui-state", null, "missing server state"],
            ["data-ui-state", "", "invalid server state"],
            ["data-ui-state", "null", "invalid server state"],
            ["data-ui-state", served.getAttribute("data-ui-state").slice(0, -1), "invalid server state"],
            ["data-ui-state", JSON.stringify([state[0], -1]), "invalid server state"],
            ["data-ui-state", JSON.stringify([state[0], "41"]), "invalid server state"],
            ["data-ui-src", "gone.wasm", "HTTP 404"],
            ["data-ui-src", "text.wasm", "WebAssembly"],
            ["data-ui-src", "odd.wasm", "no island"],
            ["data-ui-island", "other", "no island"],
        ]) {
            const [part, broken, good] = copies(2);
            if (value === null) broken.removeAttribute(attribute);
            else broken.setAttribute(attribute, value);
            const before = broken.outerHTML;
            const button = broken.querySelector("button");
            const {stop, how} = await settled(part);
            check(how(broken).includes(why), `${attribute}=${value} gave: ${how(broken)}`);
            check(broken.outerHTML === before && broken.querySelector("button") === button, `${attribute}=${value} changed the HTML`);
            check(how(good) === "ready counter", "the next island: " + how(good));
            counts(good, 41);
            stop();
        }
    },

    async a_download_that_failed_is_tried_again() {
        const real = window.fetch;
        window.fetch = async () => {
            window.fetch = real;
            return new Response("", {status: 503});
        };
        for (const wanted of ["HTTP 503", "ready counter"]) {
            const [part, host] = copies(1);
            host.setAttribute("data-ui-src", "again.wasm");
            const {stop, how} = await settled(part);
            check(how(host).includes(wanted), `not ${wanted}: ${how(host)}`);
            stop();
        }
    },

    async a_file_that_redirects_is_not_loaded() {
        // The server sends moved.wasm on to islands.wasm.
        const [part, host] = copies(1);
        host.setAttribute("data-ui-src", "moved.wasm");
        const before = host.outerHTML;
        const {stop, how} = await settled(part);
        check(how(host) === "Failed to fetch", "it gave: " + how(host));
        check(host.outerHTML === before, "the HTML after it: " + host.outerHTML);
        check((await requests()).includes(`/${code}/moved.wasm`), "moved.wasm was not asked for");
        stop();
    },

    async an_island_that_ends_while_it_starts_keeps_its_html() {
        // The app hydrates its tag, and then its first event fails.
        const real = WebAssembly.Instance;
        WebAssembly.Instance = function (module) {
            WebAssembly.Instance = real;
            return {exports: {...new real(module).exports, ui_event: () => 0}};
        };
        const [part, host] = copies(1);
        const {how} = await settled(part);
        check(how(host) === "ui-web: dispatch failed", "it gave: " + how(host));
        check(host.outerHTML === original, "the HTML after it: " + host.outerHTML);
    },

    async a_callback_that_throws_is_the_pages_error() {
        const [part, host] = copies(1);
        const wrong = new Error("the page's own");
        const seen = new Promise(done => addEventListener("unhandledrejection", event => {
            event.preventDefault();
            done(event.reason);
        }, {once: true}));
        const told = [];
        const stop = islands(part, {onReady() { throw wrong; }, onError: (_, error) => told.push(error)});
        check(await seen === wrong && !told.length, "onError heard of a running island");
        counts(host, 41);
        stop();
    },

    async only_a_function_named_for_an_island_is_called() {
        // odd.wasm has these exports with `island_` before them, so that
        // only the rule for names, or for functions, keeps them out.
        const kept = ["", "Upper", "9a", "_a", "a-b", 'a"b', "__proto__", "a\nb", "store"];
        const absent = ["constructor", "memory", "toString", "counter", "a b", "é"];
        for (const name of [...kept, ...absent]) {
            const [part, host] = copies(1);
            host.setAttribute("data-ui-island", name);
            host.setAttribute("data-ui-src", "odd.wasm");
            const {how} = await settled(part);
            check(how(host) === `ui-web: no island ${JSON.stringify(name)} in odd.wasm`, `${JSON.stringify(name)} gave: ${how(host)}`);
        }
        // The one export with a right name is called, and is no app.
        const [part, host] = copies(1);
        host.setAttribute("data-ui-island", "plain");
        host.setAttribute("data-ui-src", "odd.wasm");
        const {how} = await settled(part);
        check(!how(host).includes("no island"), "odd.wasm lost its good export: " + how(host));
    },

    async only_a_file_beside_the_loader_is_fetched() {
        const table = (await (await fetch("/sources.txt")).text()).split("\n").filter(line => line && !line.startsWith("#"));
        check(table.length > 20, "the table of files is " + table.length + " lines long");
        for (const line of table) {
            const [wanted, source] = line.split("\t");
            const [part, host] = copies(1);
            host.setAttribute("data-ui-src", source);
            const {stop, how} = await settled(part, {files: [source]});
            const refused = how(host) === `ui-web: ${JSON.stringify(source)} is no file for an island`;
            check(refused === (wanted === "no"), `${JSON.stringify(source)} gave: ${how(host)}`);
            stop();
        }
        // A right path that the page's script did not name.
        const [others, other] = copies(1);
        other.setAttribute("data-ui-src", "uploads/islands.wasm");
        const unnamed = await settled(others, {files: undefined});
        check(unnamed.how(other).includes("is not in the files"), "an unnamed file gave: " + unnamed.how(other));
        check(!(await requests()).some(path => path.startsWith(`/${code}/uploads`)), "an unnamed file was fetched");
        // Without the attribute there is no file either.
        const [part, host] = copies(1);
        host.removeAttribute("data-ui-src");
        const {how} = await settled(part);
        check(how(host).includes("is no file for an island"), "no file gave: " + how(host));
    },

    async an_island_inside_another_is_refused_and_the_outer_one_runs() {
        const [part, outer] = copies(1);
        const extra = document.createElement("p");
        extra.innerHTML = original;
        outer.append(extra);
        const inner = extra.firstElementChild;
        // The outer app takes the extra child out, which is a repair.
        const {stop, how} = await settled(part, {report() {}});
        check(how(inner).includes("is inside island counter: put the two side by side"), "the inner one: " + how(inner));
        check(how(outer) === "ready counter", "the outer one: " + how(outer));
        counts(outer, 41);
        stop();
    },

    async what_an_island_emits_reaches_the_page() {
        const [part, host] = copies(1);
        const {stop} = await settled(part);
        const heard = [];
        part.addEventListener("liked", event => heard.push([event.target, event.detail]));
        counts(host, 41);
        check(heard.length === 1 && heard[0][0] === host && heard[0][1] === 42, "heard " + heard.length);
        stop();
    },

    async what_an_island_emits_after_stop_is_dropped() {
        // Each app answers its first event, at the end of its start, with an emit.
        const frame = new TextEncoder().encode(JSON.stringify([false, false, [], [["liked", 1]], []]));
        const real = WebAssembly.Instance;
        WebAssembly.Instance = function (module) {
            const app = new real(module).exports;
            let answered = false;
            return {exports: {
                ...app,
                ui_event: () => { answered = true; return frame.length; },
                ui_bytes(length) {
                    const address = app.ui_bytes(length);
                    if (answered) new Uint8Array(app.memory.buffer, address, length).set(frame);
                    return address;
                },
            }};
        };
        try {
            for (const stops of [false, true]) {
                const [part, host] = copies(1);
                host.querySelector("span").textContent = "wrong";
                let heard = 0;
                part.addEventListener("liked", () => heard++);
                const end = islands(part, {report: () => stops && end()});
                await new Promise(done => setTimeout(done, 20));
                check(heard === (stops ? 0 : 1), `${stops ? "after" : "without"} stop the page heard ${heard}`);
                end();
            }
        } finally {
            WebAssembly.Instance = real;
        }
    },

    async an_island_that_throws_while_it_stops_leaves_none_running() {
        const real = WebAssembly.Instance;
        const wrong = new Error("no stop");
        let made = 0;
        WebAssembly.Instance = function (module) {
            const app = new real(module).exports;
            // The first one made of each set below.
            return {exports: made++ % 3 ? app : {...app, ui_stop() { throw wrong; }}};
        };
        const rejected = [];
        const reject = event => {
            event.preventDefault();
            rejected.push(event.reason);
        };
        addEventListener("unhandledrejection", reject);
        try {
            // An onError that only notes, and one that throws.
            const own = new Error("the page's own");
            for (const throws of [false, true]) {
                const [part, ...hosts] = copies(3);
                const told = [];
                let ready = 0;
                const stop = islands(part, {
                    onReady: () => ready++,
                    onError: (name, error, host) => {
                        told.push([name, error, host]);
                        if (throws) throw own;
                    },
                });
                // Not without an end: the override above has to be undone.
                for (let i = 0; ready < 3 && i < 100; i++) await new Promise(done => setTimeout(done, 20));
                check(ready === 3, ready + " islands started");
                stop();
                // Only the one that threw still has its view.
                const left = hosts.filter(host => host.childNodes.length);
                check(left.length === 1, left.length + " islands were not stopped");
                check(told.length === 1 && told[0][0] === "counter" && told[0][1] === wrong && told[0][2] === left[0],
                    "onError heard " + told.length);
            }
            // One that is stopped while it starts, here by the report of a repair.
            const [part, host] = copies(1);
            host.querySelector("span").textContent = "wrong";
            made = 0;
            const told = [];
            const end = islands(part, {report: () => end(), onError: (_, error) => told.push(error)});
            await new Promise(done => setTimeout(done, 20));
            check(told.length === 1 && told[0] === wrong, "onError heard of the starting one " + told.length);
            check(rejected.length === 1 && rejected[0] === own, "the page's own errors: " + rejected.length);
        } finally {
            removeEventListener("unhandledrejection", reject);
            WebAssembly.Instance = real;
        }
    },

    async stop_ends_the_running_ones_and_those_still_loading() {
        const [part, host] = copies(1);
        const {stop} = await settled(part);
        stop();
        check(!host.childNodes.length, "a stopped island is still there");
        const [other, waiting] = copies(1);
        const said = [];
        const note = (name, error) => said.push(String(error?.message ?? name));
        islands(other, {onReady: note, onError: note})();
        // Another island of the same file has started by now.
        (await settled(copies(1)[0])).stop();
        await new Promise(done => setTimeout(done, 20));
        check(!said.length && waiting.outerHTML === original, "an island started after stop: " + said);
        waiting.querySelector("button").click();
        check(waiting.outerHTML === original, "an island runs after stop");
        // Called from inside the start, here by the report of a repair.
        const [third, starting] = copies(1);
        starting.querySelector("span").textContent = "wrong";
        const end = islands(third, {report: () => end(), onReady: note, onError: note});
        await new Promise(done => setTimeout(done, 20));
        check(!said.length && !starting.childNodes.length, "stop missed an island that was starting: " + said);
    },
};

const failed = {};
// Some planted faults leave a test without an answer.
const seconds = code === "code" ? 10 : 3;
if ((await requests()).some(path => path === `/${code}/islands.wasm`)) failed.before = "the code came before islands() was called";
for (const [name, test] of Object.entries(tests)) {
    let timer;
    const late = new Promise((_, fail) => { timer = setTimeout(() => fail(new Error(`no answer in ${seconds} seconds`)), seconds * 1000); });
    try {
        await Promise.race([test(), late]);
    } catch (error) {
        failed[name] = String(error?.message ?? error);
    }
    clearTimeout(timer);
}
const next = await (await fetch("/result", {method: "POST", body: JSON.stringify({code, tests: Object.keys(tests), failed})})).text();
if (next) location.replace("?code=" + next);
