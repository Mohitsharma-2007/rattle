// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//
// test.js PROGRAM: the extension with the real `ui` program, and a stand-in
// for the editor. stack/ui/src/tests/editor.rs runs it.

"use strict";

const assert = require("node:assert/strict");
const Module = require("node:module");
const manifest = require("./package.json");

const EndOfLine = { LF: 1, CRLF: 2 };
let program = process.argv[2];
let clipboard = "";
let shown = [];
const commands = {};

class Range {
  constructor(start, end) {
    Object.assign(this, { start, end, isEmpty: start.offset === end.offset });
  }
}

const vscode = {
  EndOfLine,
  Range,
  workspace: { getConfiguration: (section) => ({ get: (name) => ({ "rattle-ui.program": program })[`${section}.${name}`] }) },
  env: { clipboard: { readText: async () => clipboard } },
  window: {
    showWarningMessage: (text) => shown.push(["warning", text]),
    showErrorMessage: (text) => shown.push(["error", text]),
  },
  commands: { registerTextEditorCommand: (name, run) => (commands[name] = run) },
};

/** An open file. `selected` is the text that is selected, if any. */
function open(text, selected = "") {
  const at = selected ? text.indexOf(selected) : text.length;
  const document = {
    text,
    version: 1,
    eol: text.includes("\r\n") ? EndOfLine.CRLF : EndOfLine.LF,
    getText: (range) => (range ? document.text.slice(range.start.offset, range.end.offset) : document.text),
    positionAt: (offset) => ({ offset }),
    offsetAt: (position) => position.offset,
  };
  const editor = {
    document,
    selection: new Range({ offset: at }, { offset: at + selected.length }),
    edits: [],
    edit: async (build) => {
      build({
        replace: (range, by) => {
          editor.edits.push([document.getText(range), by]);
          document.text = document.text.slice(0, range.start.offset) + by + document.text.slice(range.end.offset);
          document.version++;
        },
      });
      return true;
    },
  };
  return editor;
}

/** Runs a command, and gives what it told the user. */
async function use(name, editor) {
  shown = [];
  await commands[`rattle-ui.${name}`](editor);
  return shown;
}

const LOOSE = 'fn a() {\n    let v = markup!(div{ id:"a", "é" });\n    let w = markup!(div{ = });\n}\n';
const NEAT = 'fn a() {\n    let v = markup!(div { id: "a", "é" });\n    let w = markup!(div{ = });\n}\n';
const SKIPPED = [["warning", "ui: line 3: markup! left as written"]];

async function main() {
  const load = Module._load;
  Module._load = (name, ...rest) => (name === "vscode" ? vscode : load(name, ...rest));
  const context = { subscriptions: [] };
  require("./extension.js").activate(context);

  // The manifest names the commands there are, and no folder picks the program.
  assert.deepEqual(manifest.contributes.commands.map((c) => c.command), Object.keys(commands));
  assert.equal(context.subscriptions.length, 2);
  assert.equal(manifest.contributes.configuration.properties["rattle-ui.program"].scope, "machine");

  // Format: only what differs is replaced, and what was skipped is said.
  let editor = open(LOOSE);
  assert.deepEqual(await use("format", editor), SKIPPED);
  assert.equal(editor.document.text, NEAT);
  assert.deepEqual(editor.edits, [['{ id:', ' { id: ']]);
  await use("format", editor);
  assert.equal(editor.edits.length, 1, "a neat file is not edited");

  // A file with \r\n keeps it.
  editor = open(LOOSE.replaceAll("\n", "\r\n"));
  await use("format", editor);
  assert.equal(editor.document.text, NEAT.replaceAll("\n", "\r\n"));

  // Translate the selection, at its indentation.
  const HTML = "<ul></b><li>one</li><li>two</li></ul>";
  editor = open(`fn a() {\n    ${HTML}\n}\n`, HTML);
  assert.deepEqual(await use("translate", editor), [["warning", 'ui: StrayClose("b")']]);
  assert.equal(editor.document.text, 'fn a() {\n    markup!(ul {\n        li { "one" }\n        li { "two" }\n    })\n}\n');

  // A file with \r\n keeps it when HTML is turned into markup too.
  editor = open(`fn a() {\r\n    ${HTML}\r\n}\r\n`, HTML);
  assert.deepEqual(await use("translate", editor), [["warning", 'ui: StrayClose("b")']]);
  assert.equal(editor.document.text,
    'fn a() {\r\n    markup!(ul {\r\n        li { "one" }\r\n        li { "two" }\r\n    })\r\n}\r\n');

  // Nothing selected: the clipboard.
  clipboard = "<p>hi</p>";
  editor = open("let p = ");
  assert.deepEqual(await use("translate", editor), []);
  assert.equal(editor.document.text, 'let p = markup!(p { "hi" })');
  clipboard = "";
  assert.match((await use("translate", editor))[0][1], /no HTML element/);
  assert.equal(editor.edits.length, 1);

  // The user typed while the program ran.
  editor = open(LOOSE);
  const waiting = use("format", editor);
  editor.document.version++;
  assert.match((await waiting)[0][1], /changed in the meantime/);
  assert.equal(editor.document.text, LOOSE);

  // No such program, and one that fails.
  program = "no-such-program-here";
  assert.match((await use("format", editor))[0][1], /cannot start .*rattle-ui\.program/);
  program = process.execPath; // Node, asked to run a script named `fmt`
  assert.equal((await use("format", editor))[0][0], "error");
  assert.equal(editor.document.text, LOOSE);
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
