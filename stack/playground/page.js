// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

// The Try it page. It shows recorded.json (record.py writes it) and compiles nothing.
// All text goes in by textContent or value, so a link can put no HTML into the page.
"use strict";

// The longest text of a link after the #, in characters.
const LONGEST = 8192;
const START = "#1.";

const at = id => document.getElementById(id);
let recorded, example, file, edits = {};

function encode(value) {
    const bytes = new TextEncoder().encode(JSON.stringify(value));
    let text = "";
    for (const byte of bytes) text += String.fromCharCode(byte);
    return btoa(text).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

function decode(text) {
    const raw = atob(text.replaceAll("-", "+").replaceAll("_", "/"));
    return JSON.parse(new TextDecoder("utf-8", {fatal: true}).decode(Uint8Array.from(raw, c => c.charCodeAt(0))));
}

/** What a link holds, as [example, {path: text}], or null for one that this page did not make. */
function opened(hash) {
    if (!hash.startsWith(START) || hash.length > LONGEST) return null;
    try {
        const [name, changed] = decode(hash.slice(START.length));
        const found = recorded.examples.find(e => e.name === name);
        if (!found || Object.prototype.toString.call(changed) !== "[object Object]") return null;
        const known = Object.entries(changed).every(([path, text]) =>
            typeof text === "string" && found.files.some(f => f.path === path));
        return known ? [found, changed] : null;
    } catch {
        return null;
    }
}

function buttons(place, items, chosen, name, choose) {
    place.replaceChildren(...items.map(item => {
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = item[name];
        button.setAttribute("aria-pressed", String(item === chosen));
        button.addEventListener("click", () => {
            choose(item);
            [...place.children][items.indexOf(item)].focus();
        });
        return button;
    }));
}

/** The recording belongs to the recorded text only, so a changed text hides it. */
function compare() {
    const changed = Object.keys(edits).length > 0;
    at("recording").hidden = changed;
    at("reset").disabled = !changed;
    at("link").hidden = true;
    at("notice").textContent = changed
        ? "You changed this program. This page cannot compile it or check its proof, so it shows no result. Undo the changes to see the recording again."
        : "";
}

function show() {
    buttons(at("examples"), recorded.examples, example, "title", item => {
        example = item;
        file = item.files[0];
        edits = {};
        show();
    });
    buttons(at("files"), example.files, file, "path", item => {
        file = item;
        show();
    });
    at("path").textContent = file.path;
    at("source").value = edits[file.path] ?? file.text;
    const refused = example.expect === "refused";
    at("said").textContent = example.said ||
        "They printed nothing. That is what a build does when every proof passes.";
    at("output").textContent = refused
        ? "There is no program: the build was refused."
        : (example.output || "(it printed nothing)\n") + "\nIt ended with the status " + example.status + ".";
    at("covers").textContent = example.covers;
    at("when").textContent = "Recorded on " + recorded.date + " on x86-64 Linux, with the compiler whose SHA-256 begins with " +
        recorded.compiler.slice(0, 16) + ".";
    compare();
}

function open() {
    const link = opened(location.hash);
    [example, edits] = link ?? [recorded.examples[0], {}];
    for (const {path, text} of example.files) if (edits[path] === text) delete edits[path];
    file = example.files.find(f => f.path in edits) ?? example.files[0];
    show();
    if (!link && location.hash.length > 1) at("notice").textContent = "This link is damaged or too long, so the page shows its first example.";
}

at("source").addEventListener("input", () => {
    const text = at("source").value;
    if (text === file.text) delete edits[file.path];
    else edits[file.path] = text;
    compare();
});
at("reset").addEventListener("click", () => {
    edits = {};
    show();
    at("source").focus();
});
at("share").addEventListener("click", () => {
    const hash = START + encode([example.name, edits]);
    if (hash.length > LONGEST) {
        at("link").hidden = true;
        at("notice").textContent = "This text is too long for a link. A link holds about 6000 characters.";
        return;
    }
    const link = at("link");
    link.value = location.href.split("#")[0] + hash;
    link.hidden = false;
    link.focus();
    link.select();
});

fetch("recorded.json").then(answer => {
    if (!answer.ok) throw new Error(String(answer.status));
    return answer.json();
}).then(json => {
    recorded = json;
    addEventListener("hashchange", open);
    open();
}).catch(() => {
    at("notice").textContent = "The recorded examples did not load. Load the page again.";
});
