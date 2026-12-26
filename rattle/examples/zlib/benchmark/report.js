#!/usr/bin/env bun
// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

// Turns results/timings.csv into results/report.md and plots.
import { ok } from "assert";
import fs from "fs";
import { CODECS, EXPERIMENTS, STREAMS } from "./codecs.js";
import { plotCompression, plotDecompression } from "./plot.js";

const SETS = {
  "held-out": "held-out files",
  "held-out-32k": "pieces of 32 KiB from the held-out files",
  "held-out-4k": "pieces of 4 KiB from the held-out files",
  "silesia": "Silesia files (tuned on)",
  "canterbury": "Canterbury files (tuned on)",
};
const CONTENTS = ["binary", "genomics", "json", "misc", "png", "text", "web"];
// Files that come from one download.
const SIBLINGS = [/altai|canopee/, /foundation|source-map/, /handlebars/, /nanopore|reads.sam/, /pages|urls/, /canterbury/];
const processor = fs.readFileSync("results/machine.txt", "utf8").match(/Model name: *(.*)/)[1];

const sum = list => list.reduce((a, b) => a + b, 0);
const geometricMean = list => Math.exp(sum(list.map(Math.log)) / list.length);
const rounded = number => number.toFixed(number < 10 ? 1 : 0);

function median(list) {
  const sorted = list.toSorted((a, b) => a - b);
  return (sorted[(list.length - 1) >> 1] + sorted[list.length >> 1]) / 2;
}

// timings[set and experiment][row of the table][build][input] has the nanoseconds of each repeat's calls.
// A row is an encoder at a level, or a decoder, whose input is a file in one of the streams.
const timings = {};
for (const line of fs.readFileSync("results/timings.csv", "utf8").trimEnd().split("\n").slice(1)) {
  const [repeat, , kind, format, action, codec, build, setting, file, size, coded, times] = line.split(",");
  const [row, input] = action == "compress" ? [`${codec} ${setting}`, file] : [codec, `${setting} ${file}`];
  const rows = (timings[`${file.split("/")[1]} ${kind} ${format}`] ??= {});
  const inputs = ((rows[row] ??= {})[build] ??= {});
  const it = (inputs[input] ??= { file, setting, size: Number(size), coded: Number(coded), times: [] });
  (it.times[repeat - 1] ??= []).push(...times.split(" ").map(Number));

  // ISA-L's output may differ by a few bytes between calls.
  ok(it.coded == coded || codec == "isa-l", "a size changed between calls");
  it.coded = Math.min(it.coded, coded);
}

function summarize(inputs) {
  const list = Object.values(inputs);
  for (const input of list) {
    input.speeds = input.times.map(times => input.size / 2 ** 20 / (median(times) / 1e9));
    input.speed = median(input.speeds);
  }
  // The range is over repeats, so every input must have the same repeats: a missing one
  // (a partial run, a lost batch) otherwise prints NaN, or drops a repeat in silence.
  for (const input of list) {
    ok(
      input.speeds.length == list[0].speeds.length && [...input.speeds].every(Number.isFinite),
      `${input.file} has ${input.speeds.length} repeats, not ${list[0].speeds.length}`,
    );
  }
  const repeats = list[0].speeds.map((_, repeat) => geometricMean(list.map(it => it.speeds[repeat])));
  const speed = geometricMean(list.map(it => it.speed));
  return {
    inputs,
    speed,
    range: `${rounded(speed)} (${rounded(Math.min(...repeats))}–${rounded(Math.max(...repeats))})`,
    total: sum(list.map(it => it.size)) / sum(list.map(it => it.size / it.speed)),
    ratio: 100 * geometricMean(list.map(it => it.coded / it.size)),
    totalRatio: (100 * sum(list.map(it => it.coded))) / sum(list.map(it => it.size)),
  };
}

function fastestBuild(builds) {
  let fastest = { speed: 0 };
  for (const build in builds) {
    const summary = { build, ...summarize(builds[build]) };
    if (summary.speed > fastest.speed) fastest = summary;
  }
  return fastest;
}

const isOurs = result => result.codec.startsWith("rattle");

// On how many inputs some other codec is faster, with an output that is at most 1% longer.
function beaten(ours, results) {
  if (!isOurs(ours)) return "";
  let count = 0;
  for (const [name, input] of Object.entries(ours.inputs)) {
    const beats = other => other.inputs[name].speed > input.speed && other.inputs[name].coded <= 1.01 * input.coded;
    if (results.some(other => !isOurs(other) && beats(other))) count++;
  }
  return `${count} of ${Object.keys(ours.inputs).length}`;
}

// How many times as fast ours is, within two standard errors over downloads.
function lead(ours, other) {
  const sources = {};
  for (const [name, input] of Object.entries(ours.inputs)) {
    const source = SIBLINGS.find(it => it.test(input.file)) ?? input.file.split("@")[0];
    (sources[source] ??= []).push(input.speed / other.inputs[name].speed);
  }
  const logs = Object.values(sources).map(leads => Math.log(geometricMean(leads)));
  const mean = sum(logs) / logs.length;
  const middle = Math.exp(mean).toFixed(2);
  if (logs.length === 1) return `${middle} (range unavailable)`;
  const error = Math.sqrt(sum(logs.map(it => (it - mean) ** 2)) / (logs.length - 1) / logs.length);
  const [low, high] = [mean - 2 * error, mean + 2 * error].map(it => Math.exp(it).toFixed(2));
  return `${middle} (${low}–${high})`;
}

// The size and speed on the files whose names start with a kind of content.
function onContent(result, content) {
  const inputs = Object.values(result.inputs).filter(it => it.file.includes(`/${content}-`));
  if (!inputs.length) return "";
  const { ratio, speed } = summarize(inputs);
  return `${ratio.toFixed(1)}%, ${rounded(speed)}`;
}

let report = `# Results on ${processor}

Speeds are in MiB/s of uncompressed data. Each is the geometric mean over inputs of the median over repeats, and the
range is that of single repeats. "Total" adds up all bytes and all time instead. Where a codec has more builds, a row
has the fastest. "Beaten" counts the inputs on which another codec is faster, with an output at most 1% longer. A lead
is our speed over another's at the same level, whatever the sizes, within two standard errors. It counts
the files of one download as one. With only one download, no range can be estimated.
`;
const line = cells => (report += `| ${cells.join(" | ")} |\n`);
const heading = cells => (report += `\n| ${cells.join(" | ")} |\n${"|---".repeat(cells.length)}|\n`);

for (const set in SETS) {
  for (const [kind, format] of EXPERIMENTS) {
    const rows = timings[`${set} ${kind} ${format}`];
    if (!rows) continue;

    const [encoders, decoders] = [[], []];
    for (const [codec, { first, last }] of Object.entries(CODECS)) {
      if (!rows[codec]) continue;
      decoders.push({ codec, ...fastestBuild(rows[codec]) });
      for (let level = first; level <= last; level++) {
        encoders.push({ codec, level, ...fastestBuild(rows[`${codec} ${level}`]) });
      }
    }

    const title = `${Object.keys(encoders[0].inputs).length} ${SETS[set]}, ${format} format, ${kind} process`;
    report += `\n## ${title}\n`;
    plotCompression(`results/compress-${kind}-${format}-${set}.svg`, `${title}, ${processor}`, encoders);
    plotDecompression(`results/decompress-${kind}-${format}-${set}.svg`, `${title}, ${processor}`, decoders);

    heading(["Encoder", "Level", "Size, %", "Total", "Speed", "Total", "Beaten"]);
    for (const it of encoders) {
      const sizes = [it.ratio.toFixed(2), it.totalRatio.toFixed(2)];
      line([it.codec + it.build, it.level, ...sizes, it.range, rounded(it.total), beaten(it, encoders)]);
    }

    heading(["Decoder", "Speed", "Total", "Beaten", ...STREAMS]);
    for (const it of decoders) {
      const streams = Object.groupBy(Object.values(it.inputs), input => input.setting);
      const speeds = STREAMS.map(stream => rounded(geometricMean(streams[stream].map(input => input.speed))));
      line([it.codec + it.build, it.range, rounded(it.total), beaten(it, decoders), ...speeds]);
    }

    const usual = {
      "level 1": encoders.filter(it => it.level == 1),
      "level 6": encoders.filter(it => it.level == 6),
      "decoding": decoders,
    };
    for (const [name, results] of Object.entries(usual)) {
      const others = results.filter(it => !isOurs(it));
      heading(["Lead, " + name, ...others.map(it => it.codec)]);
      for (const ours of results.filter(isOurs)) line([ours.codec, ...others.map(other => lead(ours, other))]);

      if (set != "held-out") continue;
      heading(["By content, " + name, ...CONTENTS]);
      for (const it of results) line([it.codec, ...CONTENTS.map(content => onContent(it, content))]);
    }
  }
}
fs.writeFileSync("results/report.md", report);
