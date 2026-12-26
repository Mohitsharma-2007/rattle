// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//
// extension.js: two editor commands, each a run of the `ui` program.
//
//   rattle-ui.format     lays out every markup!( ... ) in the file (ui fmt)
//   rattle-ui.translate  puts the selected HTML, or the HTML on the clipboard
//                        when nothing is selected, in the file as markup! (ui)
//
// The program reads standard input and writes standard output. What it could
// not carry over comes on standard error, and is shown to the user.

"use strict";

const { spawn } = require("node:child_process");
const vscode = require("vscode");

// A minute, since a busy machine can take long to start a new program.
const LONGEST_RUN = 60_000; // milliseconds

/** Runs `ui` with `args` on `input`; gives what it wrote, and its notes. */
function run(args, input) {
  const program = vscode.workspace.getConfiguration("rattle-ui").get("program");
  return new Promise((resolve, reject) => {
    const child = spawn(program, args, { windowsHide: true });
    const limit = setTimeout(() => child.kill(), LONGEST_RUN);
    const written = [];
    const notes = [];
    child.stdout.on("data", (bytes) => written.push(bytes));
    child.stderr.on("data", (bytes) => notes.push(bytes));
    // (a program that ends early closes its input: how it ended says why)
    child.stdin.on("error", () => {});
    child.on("error", (error) => {
      clearTimeout(limit);
      reject(new Error(`cannot start ${program} (${error.code}); set rattle-ui.program to the ui program's path`));
    });
    child.on("close", (status, signal) => {
      clearTimeout(limit);
      const said = Buffer.concat(notes).toString().replace(/^ui: /gm, "").trim();
      if (status === 0) resolve({ text: Buffer.concat(written).toString(), said });
      else reject(new Error(said || `${program} ended with ${signal ?? status}`));
    });
    child.stdin.end(input);
  });
}

/** Replaces `from`..`to` of the file, unless it changed since `version`. */
async function replace(editor, version, from, to, text) {
  const { document } = editor;
  const range = new vscode.Range(document.positionAt(from), document.positionAt(to));
  const same = document.version === version;
  if (!same || !(await editor.edit((edit) => edit.replace(range, text)))) {
    throw new Error("the file changed in the meantime, so it was left alone");
  }
}

async function format(editor) {
  const { document } = editor;
  const { version } = document;
  const before = document.getText();
  // The program writes \n; a file with \r\n keeps it.
  const windows = document.eol === vscode.EndOfLine.CRLF;
  const { text, said } = await run(["fmt"], windows ? before.replaceAll("\r\n", "\n") : before);
  const after = windows ? text.replaceAll("\n", "\r\n") : text;
  if (after !== before) {
    // Only what differs is replaced, so the cursor and the folds stay.
    const most = Math.min(before.length, after.length);
    let start = 0;
    while (start < most && before[start] === after[start]) start++;
    let end = 0;
    while (end < most - start && before.at(-1 - end) === after.at(-1 - end)) end++;
    await replace(editor, version, start, before.length - end, after.slice(start, after.length - end));
  }
  return said;
}

async function translate(editor) {
  const { document, selection } = editor;
  const { version } = document;
  const html = selection.isEmpty ? await vscode.env.clipboard.readText() : document.getText(selection);
  const { text, said } = await run(["html"], html);
  // The program writes \n; a file with \r\n keeps it.
  const markup = text.trimEnd().replace(/\r?\n/g, document.eol === vscode.EndOfLine.CRLF ? "\r\n" : "\n");
  if (markup === "") throw new Error("there is no HTML element in the selection or on the clipboard");
  const from = document.offsetAt(selection.start);
  const line = document.getText().slice(0, from).split("\n").at(-1);
  const indent = /^[ \t]*/.exec(line)[0];
  await replace(editor, version, from, document.offsetAt(selection.end), markup.replaceAll("\n", "\n" + indent));
  return said;
}

function activate(context) {
  for (const [name, command] of Object.entries({ format, translate })) {
    context.subscriptions.push(vscode.commands.registerTextEditorCommand(`rattle-ui.${name}`, async (editor) => {
      try {
        const said = await command(editor);
        if (said) vscode.window.showWarningMessage(`ui: ${said}`);
      } catch (error) {
        vscode.window.showErrorMessage(`ui: ${error.message}`);
      }
    }));
  }
}

module.exports = { activate };
