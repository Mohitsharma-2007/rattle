// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

// Usage: node check.mjs MODULE EXPECTED
//
// MODULE is this crate as a WebAssembly module with the exports `count`, `run`, `stops`, `read`,
// `read_turns` and `copy`.
// EXPECTED is what the native program prints. Every check runs, and the exit code is 1 when one of them failed.

import { readFileSync } from "node:fs";

const [modulePath, expectedPath] = process.argv.slice(2);
const module = new WebAssembly.Module(readFileSync(modulePath));
const PAGE = 65536;
const END = 1n << 32n;
let failures = 0;
let checks = 0;

function check(name, actual, expected) {
    checks += 1;
    if (actual !== expected) {
        failures += 1;
        console.log(`FAILED ${name}: ${actual}, expected ${expected}`);
    }
}

// Without imports: a module that asks for one does not start here.
const start = () => new WebAssembly.Instance(module, {}).exports;

function ends(action) {
    try {
        action();
        return "returns";
    } catch (error) {
        if (error instanceof WebAssembly.RuntimeError || error instanceof RangeError) return "stops";
        throw error;
    }
}

function report(exports) {
    const bytes = new Uint8Array(exports.memory.buffer, exports.report.value, exports.report_bytes.value);
    return new TextDecoder().decode(bytes);
}

function sameNumbers() {
    const exports = start();
    const lines = readFileSync(expectedPath, "utf8").trim().split("\n");
    const cases = new Set();
    for (const line of lines) {
        const [index, seed, value, ...name] = line.split(" ");
        cases.add(index);
        let actual;
        try {
            actual = BigInt.asUintN(64, exports.run(Number(index), BigInt(seed))).toString();
        } catch (error) {
            actual = `${error} ${report(exports)}`;
        }
        check(`${name.join(" ")}, seed ${seed}`, actual, value);
    }
    check("number of cases", cases.size, exports.count());
}

function reports() {
    const stopped = (how) => {
        const exports = start();
        check(`stop ${how}`, ends(() => exports.stops(how)), "stops");
        return report(exports);
    };
    const has = (name, text, part) => check(`${name} in ${JSON.stringify(text.slice(-200))}`, text.includes(part), true);
    has("message of a panic", stopped(0), "the reason is 3");
    has("place of a panic", stopped(0), "main.rs");
    has("index", stopped(1), "index out of bounds");
    has("error of unwrap", stopped(2), "ParseIntError");
    has("panic after a long text", stopped(3), "after a long text");

    const exports = start();
    check("nothing to report at the start", report(exports), "");
    check("printing", ends(() => exports.stops(4)), "returns");
    check("only standard error is reported", report(exports), "a warning");
    exports.report_bytes.value = 0;
    exports.stops(4);
    check("the page can empty the report", report(exports), "a warning");

    check("endless recursion", ends(() => start().stops(6)), "stops");
    check("a wait that nothing ends", ends(() => start().stops(5)), "stops");
}

// The memory has its greatest size, so that the last address is 2^32 - 1.
function addresses() {
    const exports = start();
    exports.memory.grow(PAGE - exports.memory.buffer.byteLength / PAGE);
    check("size of the memory", BigInt(exports.memory.buffer.byteLength), END);
    const view = new DataView(exports.memory.buffer);
    const last = Number(END) - 8;
    view.setBigUint64(last, 77n, true);
    const reads = (name, at, index, expected) => {
        let actual;
        const end = ends(() => (actual = exports.read(at, index)));
        check(`read ${name}`, end === "stops" ? end : actual, expected);
    };
    // `read` takes the 8 bytes at `at` + 16 * `index` + 8.
    reads("with its end at 2^32", END - 16n, 0n, 77n);
    reads("with its end at 2^32, by the index", END - 48n, 2n, 77n);
    reads("one byte beyond the end", END - 15n, 0n, "stops");
    reads("from 2^32 on, by the offset", END - 8n, 0n, "stops");
    reads("from 2^32 on, by the index", END - 16n, 1n, "stops");
    reads("above 2^32", END + 65536n, 0n, "stops");
    reads("far above 2^32", (1n << 40n) + 65536n, 0n, "stops");
    reads("where 64 bits end", (1n << 64n) - 16n, 0n, "stops");
    reads("where the offset passes 64 bits", (1n << 64n) - 8n, 0n, "stops");

    const turns = (name, step, count, expected) => {
        let actual;
        const end = ends(() => (actual = exports.read_turns(END - 8n, step, count)));
        check(`read in turns ${name}`, end === "stops" ? end : actual, expected);
    };
    turns("of one place", 0n, 3, 462n);
    turns("of 2^32", 8n, 1, "stops");
    turns("above 2^32", 65544n, 1, "stops");

    const source = PAGE + 4096;
    const bytes = new Uint8Array(exports.memory.buffer);
    const copies = (name, from, to, size, expected) =>
        check(`copy ${name}`, ends(() => exports.copy(from, to, size)), expected);
    const text = bytes.slice(source, source + 16).join();
    copies("with its end at 2^32", BigInt(source), END - 16n, 16n, "returns");
    check("copied bytes", bytes.slice(Number(END) - 16).join(), text);
    copies("from the end of the memory", END - 16n, END - 32n, 16n, "returns");
    copies("one byte too long", BigInt(source), END - 16n, 17n, "stops");
    copies("of nothing to 2^32", BigInt(source), END, 0n, "returns");
    copies("of nothing from 2^32", END, BigInt(source), 0n, "returns");
    copies("to 2^32", BigInt(source), END, 1n, "stops");
    copies("above 2^32", BigInt(source), END + 65536n, 8n, "stops");
    copies("of 2^32 bytes and 8", BigInt(source), BigInt(source), END + 8n, "stops");
}

// The backend places each thread local once, and `std`'s allocator has its lists there. So no other thread may run in
// this memory: the module makes it itself, isn't given one, and can't share it with a worker.
function oneThread() {
    check("imports", WebAssembly.Module.imports(module).length, 0);
    const [first, second] = [start(), start()];
    check("kind of memory", Object.prototype.toString.call(first.memory.buffer), "[object ArrayBuffer]");
    check("a memory for each instance", first.memory.buffer === second.memory.buffer, false);
}

sameNumbers();
oneThread();
reports();
addresses();
console.log(`${checks} checks, ${failures} failed`);
process.exitCode = failures === 0 ? 0 : 1;
