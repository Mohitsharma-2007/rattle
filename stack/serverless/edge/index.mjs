// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//
// The Lambda@Edge function around a program that calls `serverless::edge::run`
// (issue #70). Lambda@Edge runs only Node.js and Python, so this file is the
// function: it starts the program `edge` beside it, gives it each event as a
// line and hands its answer to CloudFront.
//
// When the program fails, ends or writes anything else, the event fails and
// CloudFront answers 502. It never lets the request go on: the program may be
// what checks who may enter. The next event starts the program again.

import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const file = fileURLToPath(new URL('./edge', import.meta.url));
let program = null;
let last = 0;

function start() {
  const waiting = new Map();
  const child = spawn(file, [], { stdio: ['pipe', 'pipe', 'inherit'] });
  const started = { child, waiting };
  const end = (why) => {
    if (program === started) program = null;
    child.kill('SIGKILL');
    for (const { reject } of waiting.values()) reject(new Error(why));
    waiting.clear();
  };
  const take = (line) => {
    let said;
    try {
      said = JSON.parse(line);
    } catch {
      return end('the program wrote a line that is not an answer');
    }
    const event = waiting.get(said?.id);
    if (!event) return end('the program answered an event that nobody waits for');
    waiting.delete(said.id);
    if (said.answer) event.resolve(said.answer);
    else event.reject(new Error(String(said.error)));
  };
  let parts = [];
  child.stdout.setEncoding('utf8');
  child.stdout.on('data', (text) => {
    const lines = text.split('\n');
    while (lines.length > 1) {
      parts.push(lines.shift());
      const line = parts.join('');
      parts = [];
      take(line);
    }
    parts.push(lines[0]);
  });
  child.stdin.on('error', () => end('the program takes no events'));
  child.on('error', (error) => end(`the program did not start: ${error.message}`));
  child.on('close', (code, signal) => end(`the program ended (${signal ?? code})`));
  return started;
}

export const handler = (event) =>
  new Promise((resolve, reject) => {
    program ??= start();
    last += 1;
    program.waiting.set(last, { resolve, reject });
    program.child.stdin.write(`${JSON.stringify({ id: last, event })}\n`);
  });
