#!/usr/bin/env bun
// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

// Makes corpus/SET/FILE from sources, and checks it against corpus.sha256.
import { ok } from "assert";
import { $, Glob } from "bun";
import fs from "fs";
import path from "path";
import zlib from "zlib";

const LONGEST = 32 << 20;

const find = pattern => [...new Glob("sources/" + pattern).scanSync()].filter(it => fs.lstatSync(it).isFile()).sort();
function joined(pattern, read) {
  const files = find(pattern);
  ok(files.length, pattern);
  return Buffer.concat(files.map(it => read(it)));
}
const whole = pattern => joined(pattern, fs.readFileSync);
const unzipped = pattern => zlib.gunzipSync(whole(pattern));
const lines = list => Buffer.from(list.map(it => it + "\n").join(""));

// What the encoder of each PNG image gave to deflate.
const pixels = pattern =>
  joined(pattern, file => {
    const [bytes, stream] = [fs.readFileSync(file), []];
    for (let at = 8; at < bytes.length; at += bytes.readUInt32BE(at) + 12) {
      const chunk = bytes.subarray(at + 4, at + 8 + bytes.readUInt32BE(at));
      if (chunk.toString("latin1", 0, 4) === "IDAT") stream.push(chunk.subarray(4));
    }
    return zlib.inflateSync(Buffer.concat(stream));
  });

const pages = String(unzipped("crawl/*")).trimEnd().split("\n").map(it => JSON.parse(it));
const alignments = unzipped("python3-nanoget-examples/**/alignment.bam.gz");

const heldOut = {
  "binary-cargo": whole("cargo/usr/bin/cargo"),
  "binary-classes": await $`bsdtar -xOf ${find("scala/**/scala-compiler*.jar")} "*.class"`.bytes(),
  "binary-libwebkit": whole("libwebkit*/**/libwebkit2gtk-4.1.so*"),
  "binary-libxml2": whole("libxml2/**/libxml2.so*"),
  "binary-mariadbd": whole("mariadb*/usr/sbin/mariadbd"),
  "binary-sunpinyin": whole("sunpinyin-data/**/lm_sc.t3g"),
  "genomics-illumina.fq": unzipped("seqprep-data/**/multiplex_bad_contam_1.fq.gz"),
  "genomics-nanopore.fq": unzipped("python3-nanoget-examples/**/reads.fastq.gz"),
  "genomics-reads.bam": zlib.gunzipSync(unzipped("drop-seq-testdata/**/human_mouse_smaller.bam.gz")),
  "genomics-reads.sam": await $`samtools view --with-header --no-PG - < ${alignments}`.bytes(),
  "genomics-rrna.fa": whole("microbiomeutil-data/**/rRNA16S.gold.fasta"),
  "json-counties": whole("us-atlas/*/counties-10m.json"),
  "json-ec2": whole("python3-botocore/**/ec2/2016-11-15/service-2.json"),
  "json-languages": whole("iso-codes/**/iso_639-3.json"),
  "json-licenses": whole("spdx-license-list/*/spdx-full.json"),
  "json-policies": whole("cfn-lint/**/AdditionalSpecs/Policies.json"),
  "json-source-map": whole("foundation-sites/*/dist/css/foundation-prototype.css.map"),
  "json-time-zones": whole("moment-timezone/*/data/packed/latest.json"),
  "misc-bearoff.bd": whole("gnubg-data/**/gnubg_os0.bd"),
  "misc-manual.pdf": whole("glpk-doc/**/glpk.pdf"),
  "misc-photo.jpg": whole("mate-backgrounds/**/FreshFlower.jpg"),
  "misc-vocabulary.protobuf": whole("vocabulary/*"),
  "png-altai": pixels("plasma*/**/Altai/**/5120*.png"),
  "png-canopee": pixels("plasma*/**/Canopee/**/3840*.png"),
  "png-flower": pixels("libjxl-testdata/**/flower.png"),
  "png-icons": pixels("faenza*/usr/share/icons/Faenza/**/*.png"),
  "png-mate": pixels("ubuntu-mate*/**/Green-Wall-Logo.png"),
  "png-screenshots": pixels("kicad-doc-en/**/*.png"),
  "png-xubuntu": pixels("xubuntu-wallpapers/**/xubuntu-noble.png"),
  "text-pages": lines(pages.map(it => it.text)),
  "web-ag-grid.js": whole("ag-grid-community/*/dist/ag-grid-community.noStyle.js"),
  "web-cmake.html": whole("cmake-doc/**/*.html"),
  "web-foundation.css": whole("foundation-sites/*/dist/css/foundation-prototype.css"),
  "web-foundation.min.css": whole("foundation-sites/*/dist/css/foundation-prototype.min.css"),
  "web-handlebars.js": whole("handlebars/*/dist/handlebars.js"),
  "web-handlebars.min.js": whole("handlebars/*/dist/handlebars.min.js"),
  "web-maplibre.min.js": whole("maplibre-gl/*/dist/maplibre-gl.mjs"),
  "web-onnxruntime.wasm": whole("onnxruntime-web/*/dist/ort-wasm-simd-threaded.wasm"),
  "web-plotly.js": whole("plotly.js-dist/*/plotly.js"),
  "web-sqlite.html": whole("sqlite3-doc/**/pragma.html"),
  "web-urls": lines(pages.map(it => it.url)),
  "web-vue.js": whole("vue/*/dist/vue.global.js"),
};

async function writeWithPieces(set, name, data) {
  await Bun.write(`${set}/${name}`, data);
  for (const [suffix, size, count] of [["4k", 4096, 4], ["32k", 32768, 2]]) {
    ok(data.length >= size, `${name} is shorter than a ${suffix} piece`);
    for (let piece = 0; piece < count; piece++) {
      // Centred on its share of the file, but kept inside it: a negative start would wrap
      // round from the end in subarray and write a short or empty piece at the wrong offset.
      const centred = Math.floor(((piece + 0.5) * data.length) / count - size / 2);
      const start = Math.min(Math.max(centred, 0), data.length - size);
      await Bun.write(`${set}-${suffix}/${name}@${piece}`, data.subarray(start, start + size));
    }
  }
}

await $`rm -rf corpus training`;
for (const [name, data] of Object.entries(heldOut)) await writeWithPieces("corpus/held-out", name, data.subarray(0, LONGEST));
for (const [set, pattern] of [["canterbury", "canterbury/*/corpora/canterbury/*"], ["silesia", "silesia/**"]]) {
  for (const file of find(pattern)) await Bun.write(`corpus/${set}/${path.basename(file)}`, Bun.file(file));
}
await $`sha256sum --check --quiet ${import.meta.dir}/corpus.sha256`;

// build.sh optimizes the other codecs for this.
for (const file of find("silesia/**")) {
  await writeWithPieces("training/silesia", path.basename(file), fs.readFileSync(file).subarray(0, 1 << 20));
}
