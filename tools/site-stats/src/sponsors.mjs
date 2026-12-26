// Copyright 2026 Open Rattle contributors. Apache-2.0.
// One run of the sponsor list: `node sponsors.mjs DATA`. Writes sponsors.json,
// sponsors.svg and sponsors-dark.svg into DATA when the list could be read,
// and exits 1 with the last files left in place when it could not. The files
// hold no date, so a run that finds the same sponsors changes nothing. GitHub
// answers this question only to a token, GITHUB_TOKEN, which is never printed.
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { drawing, list, Stop } from "./sponsors.js";

const data = process.argv[2];
if (!data) {
  console.error("usage: node sponsors.mjs DATA");
  process.exit(2);
}
const token = process.env.GITHUB_TOKEN || "";
if (!token) {
  console.log("sponsors: kept the last list (no GITHUB_TOKEN to ask with)");
  process.exit(0);
}
let previous = null;
try {
  previous = JSON.parse(await readFile(join(data, "sponsors.json"), "utf8"));
} catch {
  previous = null; // no list yet, or an unreadable one: this run writes it
}
let doc;
try {
  doc = await list({ fetch: (url, init) => fetch(url, init), token, previous });
} catch (e) {
  if (!(e instanceof Stop)) throw e;
  console.error(`sponsors: kept the last list (${e.message})`);
  process.exit(1);
}
const files = [["sponsors.json", JSON.stringify(doc, null, 1) + "\n"], ["sponsors.svg", drawing(doc, "light")], ["sponsors-dark.svg", drawing(doc, "dark")]];
for (const [name, text] of files) await writeFile(join(data, name), text);
console.log(`sponsors: ${doc.total} public`);
