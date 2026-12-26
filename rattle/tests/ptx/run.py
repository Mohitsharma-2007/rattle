#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Runs the kernels of kernels/lib.rt on an NVIDIA GPU, and compares each result with the CPU's, bit for bit.

    run.py KERNELS.ptx CPU

KERNELS.ptx is what `emit_ptx` wrote, and CPU is the program of cpu/main.rt. It needs an NVIDIA driver and nothing
else. No CI job runs it, since none has a GPU.
"""

from __future__ import annotations

import ctypes as C
import os
import random
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

RESULTS = 48
THREADS = 128
MASK = 2**64 - 1


class Gpu:
    def __init__(self, ptx: bytes):
        self.driver = C.WinDLL("nvcuda.dll") if os.name == "nt" else C.CDLL("libcuda.so.1")
        self.call("cuInit", 0)
        device, context = C.c_int(), C.c_void_p()
        self.call("cuDeviceGet", C.byref(device), 0)
        name = C.create_string_buffer(256)
        self.call("cuDeviceGetName", name, 256, device)
        self.name = name.value.decode()
        self.call("cuCtxCreate_v2", C.byref(context), 0, device)

        # CU_JIT_ERROR_LOG_BUFFER and its size.
        log = C.create_string_buffer(8192)
        options = (C.c_int * 2)(5, 6)
        values = (C.c_void_p * 2)(C.addressof(log), len(log))
        self.module = C.c_void_p()
        status = self.driver.cuModuleLoadDataEx(C.byref(self.module), ptx, 2, options, values)
        if status:
            raise RuntimeError(f"the driver refuses the module ({status}): {log.value.decode()}")

    def call(self, function: str, *arguments) -> None:
        status = getattr(self.driver, function)(*arguments)
        if status:
            raise RuntimeError(f"{function} failed with CUDA error {status}")

    def buffer(self, size: int, data: bytes | None = None) -> C.c_uint64:
        address = C.c_uint64()
        self.call("cuMemAlloc_v2", C.byref(address), C.c_size_t(size))
        data = data if data is not None else bytes(size)
        self.call("cuMemcpyHtoD_v2", address, data, C.c_size_t(len(data)))
        return address

    def read(self, address: C.c_uint64, size: int) -> bytes:
        out = C.create_string_buffer(size)
        self.call("cuMemcpyDtoH_v2", out, address, C.c_size_t(size))
        return out.raw

    def launch(self, kernel: str, arguments: list, blocks: int, threads: int, shared: int = 0) -> None:
        function = C.c_void_p()
        self.call("cuModuleGetFunction", C.byref(function), self.module, kernel.encode())
        pointers = (C.c_void_p * len(arguments))(*[C.addressof(argument) for argument in arguments])
        self.call("cuLaunchKernel", function, blocks, 1, 1, threads, 1, 1, shared, None, pointers, None)
        self.call("cuCtxSynchronize")


def f32(value: float) -> bytes:
    try:
        return struct.pack("<f", value)
    except OverflowError:
        return struct.pack("<f", float("inf") if value > 0 else float("-inf"))


def check(label: str, expected: bytes, got: bytes, failures: list) -> None:
    if expected != got:
        at = next(i for i, (a, b) in enumerate(zip(expected, got)) if a != b)
        failures.append(f"{label}: byte {at} is {got[at]:#04x}, not {expected[at]:#04x}")


def vector_add(gpu: Gpu, random_numbers: random.Random, failures: list) -> int:
    count = 100_003
    a = [struct.unpack("<f", f32(random_numbers.uniform(-1e6, 1e6)))[0] for _ in range(count)]
    b = [struct.unpack("<f", f32(random_numbers.uniform(-1e-3, 1e-3)))[0] for _ in range(count)]
    blocks = (count + THREADS - 1) // THREADS
    # The elements past `count` have to stay as they are, though there are threads for them.
    capacity = blocks * THREADS
    guard = f32(-12345.0) * (capacity - count)
    one, two = (gpu.buffer(4 * capacity, b"".join(map(f32, values))) for values in (a, b))
    out = gpu.buffer(4 * capacity, f32(-12345.0) * capacity)
    gpu.launch("vector_add", [one, two, out, C.c_uint32(count)], blocks, THREADS)
    expected = b"".join(f32(x + y) for x, y in zip(a, b)) + guard
    check("vector_add", expected, gpu.read(out, 4 * capacity), failures)
    return count


def parameters(gpu: Gpu, failures: list) -> int:
    arguments = [
        C.c_uint8(200),
        C.c_int64(-5),
        C.c_uint8(1),
        C.c_double(2.5),
        C.c_int16(-2),
        C.c_float(-0.75),
        C.c_int8(-100),
        C.c_uint16(60000),
        C.c_int32(-123456),
    ]
    expected = [200, -5, 1, struct.unpack("<Q", struct.pack("<d", 2.5))[0], -2]
    expected += [struct.unpack("<I", f32(-0.75))[0], -100, 60000, -123456]
    out = gpu.buffer(8 * len(expected))
    gpu.launch("parameters", arguments + [out], 1, 1)
    check("parameters", b"".join(struct.pack("<Q", x & MASK) for x in expected), gpu.read(out, 72), failures)
    return 1


def copies(gpu: Gpu, random_numbers: random.Random, failures: list) -> int:
    count = 4 * THREADS
    bools = bytes(random_numbers.randrange(2) for _ in range(count))
    small = bytes(random_numbers.randrange(256) for _ in range(count))
    halves = [random_numbers.randrange(65536) for _ in range(count)]
    values = [random_numbers.randrange(2**32) for _ in range(count)]
    words = struct.pack(f"<{count}I", *values)

    sources = gpu.buffer(4 * count, words)
    addresses = [sources.value + 4 * random_numbers.randrange(count) for _ in range(count)]
    pointers = struct.pack(f"<{count}Q", *addresses)
    inputs = [gpu.buffer(len(data), data) for data in (bools, small, struct.pack(f"<{count}H", *halves), pointers)]
    not_bools, next_bytes = gpu.buffer(count), gpu.buffer(count)
    next_halves, pointees, same_pointers = gpu.buffer(2 * count), gpu.buffer(4 * count), gpu.buffer(8 * count)
    arguments = [inputs[0], not_bools, inputs[1], next_bytes, inputs[2], next_halves, inputs[3], pointees, same_pointers]
    gpu.launch("copies", arguments, count // THREADS, THREADS)

    check("not a bool", bytes(1 - x for x in bools), gpu.read(not_bools, count), failures)
    check("next byte", bytes((x + 1) % 256 for x in small), gpu.read(next_bytes, count), failures)
    expected = struct.pack(f"<{count}H", *[(x + 1) % 65536 for x in halves])
    check("next half", expected, gpu.read(next_halves, 2 * count), failures)
    expected = struct.pack(f"<{count}I", *[values[(x - sources.value) // 4] for x in addresses])
    check("pointees", expected, gpu.read(pointees, 4 * count), failures)
    check("pointers", pointers, gpu.read(same_pointers, 8 * count), failures)
    return count


def fields(gpu: Gpu, random_numbers: random.Random, failures: list) -> int:
    count = 4 * THREADS
    triples = [tuple(random_numbers.getrandbits(width) for width in (32, 64, 8)) for _ in range(count)]
    # As C lays out a struct of a u32, a u64 and a u8.
    data = b"".join(struct.pack("<I4xQB7x", *triple) for triple in triples)
    given = gpu.buffer(len(data), data)
    rows, sums = gpu.buffer(16 * count), gpu.buffer(8 * count)
    gpu.launch("fields", [given, rows, sums], count // THREADS, THREADS)
    expected = [0] * (4 * count)
    for index, (first, _, _) in enumerate(triples):
        expected[4 * index + index % THREADS % 4] = first
    check("rows", struct.pack(f"<{4 * count}I", *expected), gpu.read(rows, 16 * count), failures)
    expected = [(first + second + third) & MASK for first, second, third in triples]
    check("sums", struct.pack(f"<{count}Q", *expected), gpu.read(sums, 8 * count), failures)
    return 5 * count


def block_sums(gpu: Gpu, random_numbers: random.Random, failures: list) -> int:
    blocks = 300
    compared = 0
    for threads in (1, 2, 64, 256):
        values = [random_numbers.getrandbits(32) for _ in range(blocks * threads)]
        data = struct.pack(f"<{len(values)}I", *values)
        given, out = gpu.buffer(len(data), data), gpu.buffer(4 * blocks)
        gpu.launch("block_sums", [given, out], blocks, threads, 4 * threads)
        expected = [sum(values[at : at + threads]) % 2**32 for at in range(0, len(values), threads)]
        check(f"block_sums of {threads}", struct.pack(f"<{blocks}I", *expected), gpu.read(out, 4 * blocks), failures)
        compared += blocks
    return compared


def atomics(gpu: Gpu, random_numbers: random.Random, failures: list) -> int:
    count = 100_003
    blocks = (count + THREADS - 1) // THREADS
    length = C.c_uint32(count)
    for ty, code in [("u32", "I"), ("i32", "i"), ("u64", "Q"), ("i64", "q")]:
        width = 8 * struct.calcsize(code)
        narrow = lambda x: signed(x, width) if ty[0] == "i" else x % 2**width
        values = [narrow(random_numbers.getrandbits(width)) for _ in range(count)]
        total, least, most = sum(values), min(values), max(values)
        conjunction, disjunction, parity = -1, 0, 0
        for x in values:
            conjunction, disjunction, parity = conjunction & x, disjunction | x, parity ^ x
        # The cells start at the first value, so what that one does twice is undone.
        first = values[0]
        expected = [total + first, least, most, conjunction, disjunction, parity ^ first]
        start = struct.pack(f"<{6 * code}", *[first] * 6)
        given = gpu.buffer(struct.calcsize(code) * count, struct.pack(f"<{count}{code}", *values))
        cells = gpu.buffer(len(start), start)
        gpu.launch(f"atomics_{ty}", [given, cells, length], blocks, THREADS)
        check(f"atomics_{ty}", struct.pack(f"<{6 * code}", *map(narrow, expected)), gpu.read(cells, len(start)), failures)

        size = struct.calcsize(code)
        counter, last, before = gpu.buffer(size), gpu.buffer(size), gpu.buffer(size * count)
        gpu.launch(f"exchanges_{ty}", [counter, last, before, length], blocks, THREADS)
        check(f"compare_exchange_{ty}", struct.pack(f"<{code}", count), gpu.read(counter, size), failures)
        # Each thread's number was there once: all but the last were kept by the next one.
        kept = list(struct.unpack(f"<{count}{code}", gpu.read(before, size * count)))
        kept += struct.unpack(f"<{code}", gpu.read(last, size))
        if sorted(kept) != list(range(count + 1)):
            failures.append(f"exchange_{ty}: the numbers that the threads found aren't those that they left")

    for ty, code in [("f32", "f"), ("f64", "d")]:
        # Small integers, whose sum is exact in any order.
        values = [float(random_numbers.randrange(-50, 50)) for _ in range(count)]
        size = struct.calcsize(code)
        given = gpu.buffer(size * count, struct.pack(f"<{count}{code}", *values))
        total, flag = gpu.buffer(size), gpu.buffer(size)
        gpu.launch(f"atomics_{ty}", [given, total, flag, length], blocks, THREADS)
        check(f"atomics_{ty} sum", struct.pack(f"<{code}", sum(values)), gpu.read(total, size), failures)
        check(f"atomics_{ty} exchange", struct.pack(f"<{code}", 1.0), gpu.read(flag, size), failures)
    return 4 * (6 + 1 + count + 1) + 4


def nearest(number: int, digits: int) -> float:
    """The float of so many binary digits that is nearest to an integer, and even at a tie."""
    size = abs(number)
    cut = size.bit_length() - digits
    if cut > 0:
        kept, rest = divmod(size, 1 << cut)
        half = 1 << (cut - 1)
        size = kept + (rest > half or (rest == half and kept & 1)) << cut
    return float(-size if number < 0 else size)


def signed(number: int, width: int) -> int:
    number &= 2**width - 1
    return number - 2**width if number >> (width - 1) else number


def lossy_casts(gpu: Gpu, random_numbers: random.Random, failures: list) -> int:
    numbers = sorted({a for a, _ in integers(random_numbers)})
    expected = []
    for x in numbers:
        low = [x % 2**8, signed(x, 8), x % 2**16, signed(x, 16), x % 2**32, signed(x, 32)]
        expected += [value & MASK for value in low]
        for value in (x, signed(x, 64)):
            expected.append(struct.unpack("<I", struct.pack("<f", nearest(value, 24)))[0])
            expected.append(struct.unpack("<Q", struct.pack("<d", nearest(value, 53)))[0])
    count = len(numbers)
    values = gpu.buffer(8 * count, struct.pack(f"<{count}Q", *numbers))
    out = gpu.buffer(8 * len(expected))
    gpu.launch("lossy_casts", [values, out, C.c_uint32(count)], (count + THREADS - 1) // THREADS, THREADS)
    got = gpu.read(out, 8 * len(expected))
    check("lossy_casts", struct.pack(f"<{len(expected)}Q", *expected), got, failures)
    return len(expected)


def stops(gpu: Gpu, failures: list) -> int:
    """A panic in a kernel is an error of the launch. The driver's context is of no use after it, so this is last."""
    out = gpu.buffer(4)
    gpu.launch("stops", [C.c_uint32(3), out], 1, 1)
    check("stops", struct.pack("<I", 3), gpu.read(out, 4), failures)
    try:
        gpu.launch("stops", [C.c_uint32(30), out], 1, 1)
        failures.append("stops: the launch of a kernel that panics gave no error")
    except RuntimeError:
        pass
    return 2


def integers(random_numbers: random.Random) -> list:
    edges = [0, 1, 2, 3, 5, 7, 8, 31, 32, 63, 64, 100, 127, 128, 255, 256, 32767, 32768, 65535, 65536]
    edges += [2**31 - 1, 2**31, 2**32 - 1, 2**32, 2**63 - 1, 2**63, MASK, MASK - 1, MASK - 100, MASK - 127]
    pairs = [(a, b) for a in edges for b in edges]
    pairs += [(random_numbers.getrandbits(64), random_numbers.getrandbits(64)) for _ in range(4000)]
    return pairs


def floats(random_numbers: random.Random, pack: str, unpack: str, width: int, fraction: int) -> list:
    bits = lambda value: struct.unpack(unpack, struct.pack(pack, value))[0]
    top = 1 << (width - 1)
    infinity = bits(float("inf"))
    numbers = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 7.0, 127.0, 128.0, 255.0, 256.0, 32767.5, 65535.0, 65536.0]
    numbers += [2147483520.0, 2147483648.0, 4294967296.0, 9223372036854775808.0, 18446744073709551616.0, 1e30]
    edges = [bits(x) for x in numbers]
    # The least numbers, the greatest, and NaNs of both kinds.
    edges += [1, 3, (1 << fraction) - 1, 1 << fraction, infinity - 1, infinity]
    edges += [infinity | 1, infinity | 1 << (fraction - 1), infinity | 1 << (fraction - 1) | 5]
    edges += [x | top for x in edges]
    pairs = [(a, b) for a in edges for b in edges]
    pairs += [(random_numbers.getrandbits(width), random_numbers.getrandbits(width)) for _ in range(2000)]
    # Numbers that are near each other, where the rounding shows.
    near = lambda: bits(random_numbers.uniform(-1000, 1000))
    pairs += [(near(), near()) for _ in range(2000)]
    return pairs


# The results of `of_f32` and `of_f64` that are floats, so that any NaN is as good as another, with their widths.
FLOATS = {
    "of_f32": {**{i: 32 for i in [*range(14), 31]}, 29: 32, 30: 64},
    "of_f64": {**{i: 64 for i in [*range(14), 31]}, 29: 32, 30: 64},
    "of_calls": {5: 64},
}


def is_nan(bits: int, width: int) -> bool:
    infinity = 0x7F80_0000 if width == 32 else 0x7FF0_0000_0000_0000
    return bits & (2 ** (width - 1) - 1) > infinity


def compare(gpu: Gpu, cpu: str, kernel: str, pairs: list, failures: list) -> int:
    count = len(pairs)
    data = b"".join(struct.pack("<QQ", a, b) for a, b in pairs)
    with tempfile.TemporaryDirectory() as directory:
        given, written = Path(directory) / "pairs", Path(directory) / "results"
        given.write_bytes(data)
        subprocess.run([cpu, kernel, str(given), str(written)], check=True)
        expected = struct.unpack(f"<{count * RESULTS}Q", written.read_bytes())

    pairs_at, out = gpu.buffer(len(data), data), gpu.buffer(8 * count * RESULTS)
    gpu.launch(kernel, [pairs_at, out, C.c_uint32(count)], (count + THREADS - 1) // THREADS, THREADS)
    got = struct.unpack(f"<{count * RESULTS}Q", gpu.read(out, 8 * count * RESULTS))

    widths = FLOATS.get(kernel, {})
    wrong: dict = {}
    for at, (want, have) in enumerate(zip(expected, got)):
        pair, result = divmod(at, RESULTS)
        width = widths.get(result)
        if want != have and not (width and is_nan(want, width) and is_nan(have, width)):
            wrong.setdefault(result, []).append((pairs[pair], want, have))
    for result, cases in sorted(wrong.items()):
        (a, b), want, have = cases[0]
        failures.append(
            f"{kernel}, result {result}: {len(cases)} differ, first for {a:#x} and {b:#x}: CPU {want:#x}, GPU {have:#x}"
        )
    return count * RESULTS


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    gpu, cpu = Gpu(Path(sys.argv[1]).read_bytes() + b"\0"), sys.argv[2]
    random_numbers = random.Random(2026)
    failures: list = []
    compared = vector_add(gpu, random_numbers, failures)
    compared += parameters(gpu, failures)
    compared += copies(gpu, random_numbers, failures)
    compared += lossy_casts(gpu, random_numbers, failures)
    compared += fields(gpu, random_numbers, failures)
    compared += block_sums(gpu, random_numbers, failures)
    compared += atomics(gpu, random_numbers, failures)
    numbers = integers(random_numbers)
    for ty in ["u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64"]:
        compared += compare(gpu, cpu, f"of_{ty}", numbers, failures)
    compared += compare(gpu, cpu, "of_f32", floats(random_numbers, "<f", "<I", 32, 23), failures)
    compared += compare(gpu, cpu, "of_f64", floats(random_numbers, "<d", "<Q", 64, 52), failures)
    compared += compare(gpu, cpu, "of_control", numbers, failures)
    compared += compare(gpu, cpu, "of_calls", numbers, failures)
    compared += compare(gpu, cpu, "of_arrays", numbers, failures)
    compared += stops(gpu, failures)

    for failure in failures:
        print(failure)
    print(f"{gpu.name}: {compared} results, {len(failures)} kinds of difference")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
