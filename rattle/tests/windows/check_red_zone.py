#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""check_red_zone.py EXE: fails if a program that the linker wrote for Windows uses a word to or from memory below `rsp`.

Windows has no red zone: an interrupt may overwrite everything below `rsp` at any instruction. So a frame lowers `rsp` before it stores
into it, and raises `rsp` only after its last read.

The code section holds tables between the functions, so it cannot be read as one run of instructions. This looks for the bytes of the
instructions that use a frame, at every position: `mov` and the arithmetic of 64 bits and `vmovups` of 128 or 256 bits, in both
directions, with the operand `[rsp + offset]`, whose offset is one byte or four. It also looks for `lea rsp, [rbp + offset]` right before
`mov rbp, [rbp]`, which raises `rsp` above the word that it then reads. Another instruction that uses memory below `rsp`, or one that
gets there through another register, is not seen."""
import re, struct, sys

EXECUTABLE = 0x20000000
# The prefix (REX.W, or VEX with two bytes), the opcode, ModRM with the base `rsp` and an offset of one byte or four, SIB, the offset.
USE = re.compile(rb"(?=(?:[\x48\x4c][\x01\x03\x09\x0b\x21\x23\x29\x2b\x31\x33\x39\x3b\x85\x89\x8b]|[\x48\x4c]\x0f\xaf|\xc5[\x78\x7c\xf8\xfc][\x10\x11])"
                  rb"(?:[\x44\x4c\x54\x5c\x64\x6c\x74\x7c]\x24(.)|[\x84\x8c\x94\x9c\xa4\xac\xb4\xbc]\x24(....)))", re.S)  # fmt: skip

# `lea rsp, [rbp + offset]` with an offset of one byte above 0, and `mov rbp, [rbp]`.
LATE = re.compile(rb"\x48\x8d\x65[\x01-\x7f]\x48\x8b\x6d\x00")


def executable_sections(data):
    """(address, bytes) of each section that holds code."""
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    count, optional = struct.unpack_from("<H12xH", data, pe + 6)
    for index in range(count):
        header = pe + 24 + optional + 40 * index
        address, size, offset = struct.unpack_from("<III", data, header + 12)
        if struct.unpack_from("<I", data, header + 36)[0] & EXECUTABLE:
            yield address, data[offset:offset + size]


data = open(sys.argv[1], "rb").read()
uses = [(address + use.start(), int.from_bytes(use[1] or use[2], "little", signed=True))
         for address, code in executable_sections(data) for use in USE.finditer(code)]  # fmt: skip
below = [f"{at:#x} uses [rsp - {-offset}]" for at, offset in uses if offset < 0]
below += [f"{address + late.start():#x} raises rsp before it reads the saved rbp"
          for address, code in executable_sections(data) for late in LATE.finditer(code)]  # fmt: skip
if below:
    sys.exit(f"FAIL {sys.argv[1]}: {len(below)} places use memory below the stack: {', '.join(below[:5])}")
# Every function stores the caller's `rbp`, so a program with no such instruction is one that this reads wrongly.
if not uses:
    sys.exit(f"FAIL {sys.argv[1]}: no instruction uses [rsp + offset], so this did not read the code of a program")
print(f"OK   {sys.argv[1]}: none of the {len(uses)} uses of [rsp + offset] is below it")
