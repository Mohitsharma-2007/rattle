// islands.js: start the islands of a static page, each alone. The server
// draws an island as HTML with `island:` in markup! (ui_web::hydration::island),
// and nothing else on the page has code. A page with islands loads one small
// module of its own:
//
//     import {islands} from "./islands.js";
//     islands();
//
// An island's Wasm file is named from where this file is, so pages at any
// depth share it. Only the files in `files` are loaded, whatever the page's
// HTML says: islands(document, {files: ["islands.wasm", "chart.wasm"]}).
// Islands that name the same file share one download; each gets its own
// instance, so they share no state. What an island emits
// (`ui_web::emit::emit`) leaves its tag as a CustomEvent that bubbles.
//
// `onReady(name, host)` says that an island runs. One that cannot start keeps
// the server's HTML and goes to `onError(name, error, host)`; the others go on.
// `report` is for repairs, as in hydrate.js. The function that comes back
// stops every island and clears its tag.
import {mount} from "./ui.js";
import {hydrate} from "./hydrate.js";

// The compiled files by address. This is not `chunk` of lazy.js, because that
// file also registers <ui-lazy>, and a page of islands has no use for the tag.
const modules = new Map();

function load(url) {
    let module = modules.get(url);
    if (!module) {
        // No redirect: it would load from an address that `files` does not name.
        module = fetch(url, {redirect: "error"})
            .then(response => {
                if (!response.ok) throw new Error(`ui-web: ${url}: HTTP ${response.status}`);
                return response.arrayBuffer();
            })
            .then(bytes => WebAssembly.compile(bytes));
        // A failed one is forgotten, so that the next island tries again.
        module.catch(() => modules.delete(url));
        modules.set(url, module);
    }
    return module;
}

// The page's HTML says which file is fetched and which export is called, so
// both have a fixed shape. They are the rules of `is_source` in src/lazy.rs and
// `is_name` in ui/src/island.rs.
const isName = name => /^[a-z][a-z0-9_]*$/.test(name);
const isSource = source => /^[A-Za-z0-9._~\/-]*\.wasm$/.test(source) &&
    source.split("/").every(part => part !== "" && part !== "..");

export function islands(root = document, {files = ["islands.wasm"], onReady, onError = console.error, report} = {}) {
    const stops = [];
    let stopped = false;

    async function start(host) {
        let name, drawn;
        try {
            name = host.getAttribute("data-ui-island");
            const source = host.getAttribute("data-ui-src") ?? "";
            const outer = host.parentElement?.closest("[data-ui-island]");
            if (outer) {
                throw new Error(`ui-web: island ${name} is inside island ${outer.getAttribute("data-ui-island")}: ` +
                    "put the two side by side, or make it a part of the outer one's view");
            }
            if (!isSource(source)) throw new Error(`ui-web: ${JSON.stringify(source)} is no file for an island`);
            if (!files.includes(source)) throw new Error(`ui-web: ${source} is not in the files that islands() was given`);
            const missing = `ui-web: no island ${JSON.stringify(name)} in ${source}`;
            if (!isName(name)) throw new Error(missing);
            const module = await load(new URL(source, import.meta.url).href);
            if (stopped) return;
            const app = new WebAssembly.Instance(module).exports;
            const resume = Object.hasOwn(app, "island_" + name) ? app["island_" + name] : null;
            if (typeof resume !== "function") throw new Error(missing);
            drawn = host.cloneNode(true);
            const stop = mount(host, {...app, ui_hydrate: resume}, {
                hydrate, report,
                emit: (type, detail) => {
                    if (!stopped) host.dispatchEvent(new CustomEvent(type, {detail, bubbles: true, composed: true}));
                },
            });
            // What onError throws here is the page's error, and ends no loop.
            const end = () => {
                try {
                    stop();
                } catch (error) {
                    (async () => onError(name, error, host))();
                }
            };
            // A listener that heard from the starting app may have called stop.
            if (stopped) return end();
            stops.push(end);
        } catch (error) {
            // An app that ends while it starts, on text typed early say, may
            // have changed its tag or cleared it.
            if (drawn && host.innerHTML !== drawn.innerHTML) host.replaceChildren(...drawn.childNodes);
            if (!stopped) onError(name, error, host);
            return;
        }
        // Outside the try: a callback that throws is the page's error.
        onReady?.(name, host);
    }

    for (const host of root.querySelectorAll("[data-ui-island]")) start(host);
    return () => {
        stopped = true;
        for (const end of stops.splice(0)) end();
    };
}
