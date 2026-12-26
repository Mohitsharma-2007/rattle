// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//
// The editor's side of the Rattle language server: starts the program that the
// user's own settings name, and shows its errors, hovers, definitions,
// references and completions. It has no other parts, downloads nothing and
// sends nothing.
"use strict";

const vscode = require("vscode");
const {Client} = require("./client.js");

const FILES = {language: "rattle", scheme: "file"};

let log, problems;
// The server that runs now, and whether it knows the open files.
let client = null, isReady = false;
// The end of the last start or stop, so that two never overlap.
let last = Promise.resolve();

function activate(context) {
    log = vscode.window.createOutputChannel("Rattle language server");
    problems = vscode.languages.createDiagnosticCollection("rattle-lsp");
    const {workspace, languages} = vscode;
    context.subscriptions.push(
        log,
        problems,
        vscode.commands.registerCommand("rattle-lsp.restart", restart),
        workspace.onDidChangeConfiguration((change) => change.affectsConfiguration("rattle-lsp") && restart()),
        workspace.onDidChangeWorkspaceFolders(restart),
        workspace.onDidGrantWorkspaceTrust(restart),
        workspace.onDidOpenTextDocument(opened),
        workspace.onDidChangeTextDocument(({document}) => tell("didChange", document, {
            textDocument: {uri: document.uri.toString(), version: document.version},
            contentChanges: [{text: document.getText()}],
        })),
        workspace.onDidSaveTextDocument((document) => tell("didSave", document)),
        workspace.onDidCloseTextDocument((document) => tell("didClose", document)),
        languages.registerDocumentSymbolProvider(FILES, {provideDocumentSymbols: symbols}),
        languages.registerHoverProvider(FILES, {provideHover: hover}),
        languages.registerDefinitionProvider(FILES, {provideDefinition: definition}),
        languages.registerReferenceProvider(FILES, {provideReferences: references}),
        languages.registerCompletionItemProvider(FILES, {provideCompletionItems: completion}, ".", ":"),
    );
    return restart();
}

function deactivate() {
    return next(stop);
}

function restart() {
    return next(async () => {
        await stop();
        await start();
    });
}

function next(step) {
    last = last.then(step).catch((error) => log.appendLine(String(error)));
    return last;
}

async function stop() {
    const old = client;
    client = null;
    isReady = false;
    problems.clear();
    await old?.stop();
}

// A setting from the user's own settings: a workspace never chooses what runs.
function setting(name) {
    const found = vscode.workspace.getConfiguration("rattle-lsp").inspect(name);
    return found?.globalValue ?? found?.defaultValue;
}

async function start() {
    const program = setting("path"), check = setting("check") ?? [];
    if (!program || !vscode.workspace.isTrusted) {
        log.appendLine(program ? "No server: the workspace is not trusted." : "No server: rattle-lsp.path is empty.");
        return;
    }
    if (typeof program !== "string" || !Array.isArray(check) || !check.every((word) => typeof word === "string")) {
        vscode.window.showErrorMessage("Rattle: rattle-lsp.path must be a text and rattle-lsp.check a list of texts.");
        return;
    }
    const started = new Client(program, check.length ? ["--", ...check] : [], {
        onNotice: notice,
        onText: (text) => log.append(text),
        onEnd: (why) => ended(started, why),
    });
    client = started;
    const folders = (vscode.workspace.workspaceFolders ?? []).map(({uri, name}) => ({uri: uri.toString(), name}));
    const answer = await started.ask("initialize", {
        processId: process.pid,
        rootUri: folders[0]?.uri ?? null,
        workspaceFolders: folders,
        capabilities: {textDocument: {documentSymbol: {hierarchicalDocumentSymbolSupport: true}}},
    });
    if (!answer || client !== started) return;
    started.tell("initialized", {});
    isReady = true;
    vscode.workspace.textDocuments.forEach(opened);
}

function ended(which, why) {
    if (client !== which) return;
    client = null;
    isReady = false;
    problems.clear();
    vscode.window.showErrorMessage(`The Rattle language server stopped: ${why}`, "Restart")
        .then((pressed) => pressed && restart());
}

function opened(document) {
    tell("didOpen", document, {textDocument: {
        uri: document.uri.toString(),
        languageId: document.languageId,
        version: document.version,
        text: document.getText(),
    }});
}

function tell(what, document, params = {textDocument: {uri: document.uri.toString()}}) {
    if (isReady && document.languageId === FILES.language && document.uri.scheme === FILES.scheme) {
        client.tell(`textDocument/${what}`, params);
    }
}

function ask(what, document, {line, character}, context) {
    if (!isReady) return null;
    return client.ask(`textDocument/${what}`, {textDocument: {uri: document.uri.toString()}, position: {line, character}, context});
}

async function hover(document, position) {
    const found = await ask("hover", document, position);
    // Not trusted, so that a link in a doc comment can't run an editor command.
    return found && new vscode.Hover(new vscode.MarkdownString(found.contents.value));
}

async function definition(document, position) {
    return (await ask("definition", document, position))?.map(place);
}

async function references(document, position, {includeDeclaration}) {
    return (await ask("references", document, position, {includeDeclaration}))?.map(place);
}

async function completion(document, position) {
    const found = await ask("completion", document, position);
    if (!found) return null;
    const items = found.items.map(({label, kind, sortText, detail}) => {
        // The protocol counts kinds from 1, the editor from 0.
        const item = new vscode.CompletionItem(label, kind - 1);
        return Object.assign(item, {sortText, detail});
    });
    return new vscode.CompletionList(items, found.isIncomplete);
}

async function symbols(document) {
    if (!isReady) return null;
    const found = await client.ask("textDocument/documentSymbol", {textDocument: {uri: document.uri.toString()}});
    return found?.map(symbol);
}

function symbol({name, kind, range: whole, selectionRange, children = []}) {
    const item = new vscode.DocumentSymbol(name, "", kind - 1, range(whole), range(selectionRange));
    item.children = children.map(symbol);
    return item;
}

function notice(method, params) {
    if (method === "textDocument/publishDiagnostics") {
        problems.set(vscode.Uri.parse(params.uri), params.diagnostics.map(problem));
    } else if (method === "window/showMessage") {
        vscode.window.showErrorMessage(`Rattle: ${params.message}`);
    } else if (method === "window/logMessage") {
        log.appendLine(params.message);
    }
}

function problem({range: where, severity, source, message, code, relatedInformation = []}) {
    const {Diagnostic, DiagnosticRelatedInformation} = vscode;
    // The protocol counts severities from 1, the editor from 0.
    return Object.assign(new Diagnostic(range(where), message, severity - 1), {
        source,
        code,
        relatedInformation: relatedInformation.map((note) => new DiagnosticRelatedInformation(place(note.location), note.message)),
    });
}

function place({uri, range: where}) {
    return new vscode.Location(vscode.Uri.parse(uri), range(where));
}

function range({start, end}) {
    return new vscode.Range(start.line, start.character, end.line, end.character);
}

module.exports = {activate, deactivate};
