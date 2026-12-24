#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Write inputs for record.c: every instruction of the model, each with many operands and states.

    python3 -B inputs.py [COUNT]    COUNT cases of each instruction (1000)

The output is the same each time. Where the architecture lets a processor choose, or where the access
would fault, there is no case: a pair that loads one register twice or writes back to a register that it
transfers, a stack pointer that isn't a multiple of 16 under a load or store, and an atomic instruction at
an unaligned address.
"""
import random
import sys

MASK = (1 << 64) - 1
SLOT = 0x200000000800
PAGE = 0x200000000000
WINDOW = 0x300000001000
WINDOW_BYTES = 256
EDGES = [0, 1, 2, 7, 8, 15, 16, 31, 32, 63, 64, 0x7F, 0x80, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x7FFFFFFF,
         0x80000000, 0xFFFFFFFF, 1 << 32, (1 << 63) - 1, 1 << 63, MASK - 1, MASK]


class Case:
    def __init__(self, r):
        self.r = r
        self.x = {}
        self.v = {}
        self.sp = None
        self.memory = None

    def value(self):
        kind = self.r.randrange(4)
        if kind == 0:
            return self.r.choice(EDGES)
        x = self.r.getrandbits(64)
        if kind == 1:
            return x
        x >>= self.r.randrange(64)
        return x if kind == 2 else -x & MASK

    def reg(self, stack=False):
        """A register for a field where 31 is the zero register, or with `stack` the stack pointer."""
        n = 31 if self.r.randrange(8) == 0 else self.r.randrange(31)
        if n != 31:
            self.x.setdefault(n, self.value())
        elif stack and self.sp is None:
            self.sp = self.value()
        return n

    def number(self, double, near=None):
        """The bits of a floating-point number: of any size, on an edge, or close to the number `near`."""
        fraction, exponent = (52, 11) if double else (23, 8)
        width = fraction + exponent + 1
        top = (1 << exponent) - 1
        sign = self.r.randrange(2) << width - 1
        low = self.r.choice([0, 1, (1 << fraction) - 1, 1 << fraction - 1, self.r.getrandbits(fraction)])
        kind = self.r.randrange(8)
        if near is not None and kind < 4:  # the same, or a few steps or a few powers of two away
            step = self.r.choice([0, 0, 1, -1, self.r.randrange(-8, 9)])
            power = self.r.choice([0, 0, 1, -1, fraction, -fraction, -fraction - 1, -fraction - 2])
            return near + step + (power << fraction) & (1 << width) - 1 ^ sign
        if kind == 4:  # zero and the numbers with no leading one
            return sign | self.r.choice([0, low])
        if kind == 5:  # infinity and what is no number, of both kinds
            return sign | top << fraction | self.r.choice([0, low])
        if kind == 6:  # near one and up to where the integers end, with halves among them
            power = self.r.randrange(-3, 67)
            kept = max(power, 0) + self.r.randrange(3)
            low = self.r.getrandbits(fraction) >> max(fraction - kept, 0) << max(fraction - kept, 0)
            return sign | (top // 2 + power) << fraction | low
        return sign | self.r.randrange(top) << fraction | low

    def float(self, double, near=None):
        """A vector register whose low bits hold a number, below bits that the instruction ignores."""
        n = self.r.randrange(32)
        if n not in self.v:
            width = 64 if double else 32
            other = self.v[near] & (1 << width) - 1 if near is not None else None
            self.v[n] = self.r.getrandbits(128 - width) << width | self.number(double, other)
        return n

    def target_register(self):
        """A vector register to write, with bits in it that have to go."""
        n = self.r.randrange(32)
        self.v.setdefault(n, self.r.getrandbits(128))
        return n

    def same(self, a, b):
        """Now and then the operands are equal, so that flags see a zero."""
        if a in self.x and b in self.x and self.r.randrange(8) == 0:
            self.x[a] = self.x[b]

    def base(self, offset, reach, align=1, but=()):
        """A base register from which `offset` leads into the window, to `reach` bytes there."""
        self.memory = [self.value() for _ in range(WINDOW_BYTES // 8)]
        n = 31 if self.r.randrange(4) == 0 else self.r.choice([i for i in range(31) if i not in but])
        self.at = self.r.choice([at for at in range(0, WINDOW_BYTES - reach + 1, align)
                                 if n != 31 or (at - offset) % 16 == 0])
        address = WINDOW + self.at - offset
        if n == 31:
            self.sp = address
            return n
        if self.r.randrange(4) == 0:  # a tag, which Linux lets the processor ignore
            address = (address & ~(0xFF << 56)) | self.r.getrandbits(8) << 56
        self.x[n] = address & MASK
        return n

    def there(self, count):
        """The number that `count` bytes of memory hold where the instruction goes."""
        data = b"".join(w.to_bytes(8, "little") for w in self.memory)
        return int.from_bytes(data[self.at:self.at + count], "little")

    def target(self, bits):
        """A distance in words: to near by, or as far as the field reaches, where nothing is mapped."""
        if self.r.randrange(2):
            return self.r.choice([i for i in range(-512, 512) if i]) & (1 << bits) - 1
        while True:
            far = self.r.getrandbits(bits)
            if far:
                return far


def arithmetic_immediate(base, flags):
    def make(c):
        rn = c.reg(stack=True)
        rd = c.reg(stack=not flags)
        imm = c.r.choice([0, 1, 0x7FF, 0x800, 0xFFF, c.r.getrandbits(12)])
        if flags and rn in c.x and c.r.randrange(8) == 0:
            c.x[rn] = imm
        return base | imm << 10 | rn << 5 | rd
    return make


def shifted(base):
    def make(c):
        rd, rn, rm = c.reg(), c.reg(), c.reg()
        c.same(rn, rm)
        amount = 0 if c.r.randrange(3) == 0 else c.r.randrange(64)
        return base | rm << 16 | amount << 10 | rn << 5 | rd
    return make


def extended(base, flags):
    def make(c):
        rn = c.reg(stack=True)
        rd = c.reg(stack=not flags)
        rm = c.reg()
        c.same(rn, rm)
        return base | rm << 16 | c.r.randrange(8) << 13 | c.r.randrange(5) << 10 | rn << 5 | rd
    return make


def move(base):
    return lambda c: base | c.r.randrange(4) << 21 | c.r.choice([0, 1, 0xFFFF, c.r.getrandbits(16)]) << 5 | c.reg()


def logical_immediate(base, flags):
    def make(c):
        rn = c.reg()
        rd = c.reg(stack=not flags)
        size = c.r.choice([2, 4, 8, 16, 32, 64])
        ones = c.r.randrange(size - 1)  # one less than their number; all ones isn't a mask
        imms = ones if size == 64 else (-2 * size & 0x3F) | ones
        return base | (size == 64) << 22 | c.r.randrange(64) << 16 | imms << 10 | rn << 5 | rd
    return make


def one(base, sizes):
    def make(c):
        size = c.r.choice(sizes)
        imm = c.r.choice([0, 1, 31, 0x7FF, 0x800, 0xFFF, c.r.getrandbits(12)])
        rn = c.base(imm << size, 1 << size)
        rt = c.reg()
        return base | size << 30 | imm << 10 | rn << 5 | rt
    return make


def unscaled(base):
    def make(c):
        size = c.r.randrange(4)
        imm = c.r.choice([-256, -1, 0, 1, 255, c.r.randrange(-256, 256)])
        rn = c.base(imm, 1 << size)
        return base | size << 30 | (imm & 0x1FF) << 12 | rn << 5 | c.reg()
    return make


def ordered(base):
    def make(c):
        size = c.r.randrange(4)
        rn = c.base(0, 1 << size, align=1 << size)
        return base | size << 30 | rn << 5 | c.reg()
    return make


def atomic(base, compares=False):
    def make(c):
        size = c.r.randrange(4)
        rs, rt = c.reg(), c.reg()
        rn = c.base(0, 1 << size, align=1 << size)
        if compares and rs not in (31, rn) and c.r.randrange(2):  # equal, but for the bits above the width
            c.x[rs] = (c.r.getrandbits(64) << (8 << size) | c.there(1 << size)) & MASK
        return base | size << 30 | rs << 16 | rn << 5 | rt
    return make


def pair(base, load):
    def make(c):
        index = c.r.randrange(1, 4)
        imm = c.r.choice([-64, -1, 0, 1, 63, c.r.randrange(-64, 64)])
        rt, rt2 = c.reg(), c.reg()
        while load and rt == rt2:
            rt2 = c.reg()
        rn = c.base(0 if index == 1 else 8 * imm, 16, but=() if index == 2 else (rt, rt2))
        return base | index << 23 | (imm & 0x7F) << 15 | rt2 << 10 | rn << 5 | rt
    return make


def zero_branch(base):
    def make(c):
        rt = c.reg()
        if rt != 31 and c.r.randrange(2):
            c.x[rt] = c.r.choice([0, 1 << c.r.randrange(64)])
        return base | c.target(19) << 5 | rt
    return make


def bit_branch(base):
    def make(c):
        bit = c.r.randrange(64)
        return base | bit >> 5 << 31 | (bit & 31) << 19 | c.target(14) << 5 | c.reg()
    return make


def register_branch(base):
    def make(c):
        rn = c.r.randrange(31)
        c.x[rn] = PAGE + 4 * c.r.choice([i for i in range(1024) if PAGE + 4 * i != SLOT])
        if c.r.randrange(2):
            c.x[rn] |= c.r.getrandbits(8) << 56
        return base | rn << 5
    return make


def three(base):
    def make(c):
        rd, rn, rm = c.reg(), c.reg(), c.reg()
        c.same(rn, rm)
        return base | rm << 16 | rn << 5 | rd
    return make


def divide(base):
    def make(c):
        word = three(base)(c)
        if c.r.randrange(8) == 0:  # the one signed quotient that doesn't fit
            c.x.update({n: v for n, v in ((word >> 5 & 31, 1 << 63), (word >> 16 & 31, MASK)) if n != 31})
        return word
    return make


def two(base):
    return lambda c: base | c.reg() << 5 | c.reg()


def bitfield(base):
    return lambda c: base | c.r.randrange(64) << 16 | c.r.randrange(64) << 10 | c.reg() << 5 | c.reg()


def multiply_add(base):
    return lambda c: base | c.reg() << 16 | c.reg() << 10 | c.reg() << 5 | c.reg()


def select(base):
    return lambda c: base | c.reg() << 16 | c.r.randrange(16) << 12 | c.reg() << 5 | c.reg()


def float_three(base):
    def make(c):
        double = c.r.randrange(2)
        rn = c.float(double)
        rm = c.float(double, near=rn)
        return base | double << 22 | rm << 16 | rn << 5 | c.target_register()
    return make


def float_multiply_add(base):
    def make(c):
        double = c.r.randrange(2)
        fraction, bias, width = (52, 1023, 64) if double else (23, 127, 32)
        rn = c.float(double)
        rm = c.float(double, near=rn if c.r.randrange(2) else None)
        ra = c.r.randrange(32)
        if ra not in c.v:
            low = (1 << width) - 1
            # Close to the product, or to its negative, so that most of it cancels.
            product = (c.v[rn] & low) + (c.v[rm] & low) - (bias << fraction) & low
            c.v[ra] = c.r.getrandbits(128 - width) << width | (
                product ^ c.r.randrange(2) << width - 1 if c.r.randrange(2) else c.number(double, product))
        return base | double << 22 | rm << 16 | ra << 10 | rn << 5 | c.target_register()
    return make


def float_two(base):
    """One operand; `base` holds the bits of the form, and bit 22 says which numbers it reads."""
    def make(c):
        double = c.r.randrange(2)
        return base | double << 22 | c.float(double) << 5 | c.target_register()
    return make


def float_compare(base):
    def make(c):
        double = c.r.randrange(2)
        rn = c.float(double)
        return base | double << 22 | c.float(double, near=rn) << 16 | rn << 5
    return make


def float_convert(c):
    double = c.r.randrange(2)  # what it reads
    rn = c.float(double)
    if double and c.r.randrange(2):  # one that a float can hold, or almost
        bits = c.number(False)
        exponent = bits >> 23 & 0xFF
        spread = c.r.choice([0, 1, 1 << 28, (1 << 28) - 1, (1 << 28) + 1, c.r.getrandbits(29)])
        c.v[rn] = (bits >> 31) << 63 | (exponent + 896 - c.r.choice([0, 0, 24])) << 52 | (bits & 0x7FFFFF) << 29 | spread
    return (0x1E624000 if double else 0x1E22C000) | rn << 5 | c.target_register()


def bits_to_float(base):
    def make(c):
        double = c.r.randrange(2)
        return base | double << 31 | double << 22 | c.reg() << 5 | c.target_register()
    return make


def bits_from_float(base):
    def make(c):
        double = c.r.randrange(2)
        return base | double << 31 | double << 22 | c.float(double) << 5 | c.reg()
    return make


def to_integer(base):
    def make(c):
        double = c.r.randrange(2)
        return base | c.r.randrange(2) << 31 | double << 22 | c.float(double) << 5 | c.reg()
    return make


def from_integer(base):
    return lambda c: (base | c.r.randrange(2) << 31 | c.r.randrange(2) << 22 | c.reg() << 5 |
                      c.target_register())


def vector_two(base):
    def make(c):
        rn = c.target_register()
        return base | rn << 5 | c.target_register()
    return make


def first_byte(c):
    return 0x0E013C00 | c.target_register() << 5 | c.reg()


# By the names of the model's constructors; A64Compare.lean refuses a recording that lacks one.
FORMS = {
    "addImm": arithmetic_immediate(0x91000000, False),
    "subImm": arithmetic_immediate(0xD1000000, False),
    "addReg": shifted(0x8B000000),
    "subReg": shifted(0xCB000000),
    "movZ": move(0xD2800000),
    "movK": move(0xF2800000),
    "ldr": one(0x39400000, [3]),
    "str": one(0x39000000, [3]),
    "b": lambda c: 0x14000000 | c.target(26),
    "bl": lambda c: 0x94000000 | c.target(26),
    "ret": register_branch(0xD65F0000),
    "addsImm": arithmetic_immediate(0xB1000000, True),
    "subsImm": arithmetic_immediate(0xF1000000, True),
    "addsReg": shifted(0xAB000000),
    "subsReg": shifted(0xEB000000),
    "andReg": shifted(0x8A000000),
    "orrReg": shifted(0xAA000000),
    "eorReg": shifted(0xCA000000),
    "andsReg": shifted(0xEA000000),
    "bCond": lambda c: 0x54000000 | c.target(19) << 5 | c.r.randrange(16),
    "cbz": zero_branch(0xB4000000),
    "cbnz": zero_branch(0xB5000000),
    "addExt": extended(0x8B200000, False),
    "subExt": extended(0xCB200000, False),
    "addsExt": extended(0xAB200000, True),
    "subsExt": extended(0xEB200000, True),
    "tbz": bit_branch(0x36000000),
    "tbnz": bit_branch(0x37000000),
    "andImm": logical_immediate(0x92000000, False),
    "orrImm": logical_immediate(0xB2000000, False),
    "eorImm": logical_immediate(0xD2000000, False),
    "andsImm": logical_immediate(0xF2000000, True),
    "stp": pair(0xA8000000, False),
    "ldp": pair(0xA8400000, True),
    "movN": move(0x92800000),
    "addImmHigh": arithmetic_immediate(0x91400000, False),
    "subImmHigh": arithmetic_immediate(0xD1400000, False),
    "adr": lambda c: 0x10000000 | c.r.randrange(4) << 29 | c.r.getrandbits(19) << 5 | c.reg(),
    "ornReg": shifted(0xAA200000),
    "adc": three(0x9A000000),
    "adcs": three(0xBA000000),
    "sbc": three(0xDA000000),
    "sbcs": three(0xFA000000),
    "udiv": divide(0x9AC00800),
    "sdiv": divide(0x9AC00C00),
    "lslv": three(0x9AC02000),
    "lsrv": three(0x9AC02400),
    "asrv": three(0x9AC02800),
    "rorv": three(0x9AC02C00),
    "rorvW": three(0x1AC02C00),
    "umulh": three(0x9BC07C00),
    "smulh": three(0x9B407C00),
    "rbit": two(0xDAC00000),
    "rev": two(0xDAC00C00),
    "clz": two(0xDAC01000),
    "rev16W": two(0x5AC00400),
    "revW": two(0x5AC00800),
    "ubfm": bitfield(0xD3400000),
    "sbfm": bitfield(0x93400000),
    "madd": multiply_add(0x9B000000),
    "msub": multiply_add(0x9B008000),
    "csel": select(0x9A800000),
    "csinc": select(0x9A800400),
    "ldrPart": one(0x39400000, [0, 1, 2]),
    "strPart": one(0x39000000, [0, 1, 2]),
    "ldur": unscaled(0x38400000),
    "stur": unscaled(0x38000000),
    "ldar": ordered(0x08DFFC00),
    "stlr": ordered(0x089FFC00),
    "ldaddal": atomic(0x38E00000),
    "ldclral": atomic(0x38E01000),
    "ldeoral": atomic(0x38E02000),
    "ldsetal": atomic(0x38E03000),
    "ldsmaxal": atomic(0x38E04000),
    "ldsminal": atomic(0x38E05000),
    "ldumaxal": atomic(0x38E06000),
    "lduminal": atomic(0x38E07000),
    "swpal": atomic(0x38E08000),
    "casal": atomic(0x08E0FC00, compares=True),
    "br": register_branch(0xD61F0000),
    "blr": register_branch(0xD63F0000),
    "nop": lambda c: 0xD503201F,
    "yield": lambda c: 0xD503203F,
    "dmbIsh": lambda c: 0xD5033BBF,
    "fadd": float_three(0x1E202800),
    "fsub": float_three(0x1E203800),
    "fmul": float_three(0x1E200800),
    "fdiv": float_three(0x1E201800),
    "fmax": float_three(0x1E204800),
    "fmin": float_three(0x1E205800),
    "fmaxnm": float_three(0x1E206800),
    "fminnm": float_three(0x1E207800),
    "fmadd": float_multiply_add(0x1F000000),
    "fabs": float_two(0x1E20C000),
    "fneg": float_two(0x1E214000),
    "fsqrt": float_two(0x1E21C000),
    "frintn": float_two(0x1E244000),
    "frintp": float_two(0x1E24C000),
    "frintm": float_two(0x1E254000),
    "frintz": float_two(0x1E25C000),
    "frinta": float_two(0x1E264000),
    "fcmp": float_compare(0x1E202000),
    "fcvt": float_convert,
    "fmovTo": bits_to_float(0x1E270000),
    "fmovFrom": bits_from_float(0x1E260000),
    "fcvtzs": to_integer(0x1E380000),
    "fcvtzu": to_integer(0x1E390000),
    "scvtf": from_integer(0x1E220000),
    "ucvtf": from_integer(0x1E230000),
    "cnt": vector_two(0x0E205800),
    "addv": vector_two(0x0E31B800),
    "umov": first_byte,
}
BRANCHES = {"b", "bl", "ret", "br", "blr", "bCond", "cbz", "cbnz", "tbz", "tbnz"}


def case(name, number):
    c = Case(random.Random(f"{name} {number}"))
    word = FORMS[name](c)
    c.x.setdefault(c.r.randrange(31), c.value())  # one that the instruction may well not name
    state = [f"x{n}={v:016x}" for n, v in sorted(c.x.items())]
    state += [f"v{n}={v:032x}" for n, v in sorted(c.v.items())]
    if c.sp is not None:
        state.append(f"sp={c.sp:016x}")
    state += [f"nzcv={c.r.randrange(16):x}", f"pc={SLOT:016x}"]
    kind = "memory" if c.memory else "control" if name in BRANCHES else "float" if c.v else "integer"
    memory = "-"
    if c.memory:
        memory = f"{WINDOW:x}:" + b"".join(w.to_bytes(8, "little") for w in c.memory).hex()
    return "\t".join([f"{name}-{number}", kind, name, "-", f"{word:08x}", " ".join(state), memory])


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 1000
    for name in FORMS:
        for number in range(count):
            print(case(name, number))


if __name__ == "__main__":
    main()
