# AArch64 (A64) model

A Lean 4 model of 64-bit A64 user mode, in the style of `x86-model/x86/lean`. It
has no dependencies beyond Lean core. Tracking issue:
[#7](https://github.com/openrattleorg/rattle/issues/7).

## Scope

64-bit A64, user mode. Decode, encode and execute for:

- `ADD`/`SUB`, immediate and register variants (the register variant takes
  an LSL shift amount only)
- `ADD`/`SUB` immediate shifted by 12, `ADR`, `MOVZ`/`MOVK`/`MOVN`
- `ADC`/`ADCS`/`SBC`/`SBCS`, `MADD`/`MSUB` (so `MUL`), `UMULH`/`SMULH`,
  `UDIV`/`SDIV`
- `UBFM`/`SBFM` (so shifts by a constant and `UXTB`, `SXTW` and kin),
  `LSLV`/`LSRV`/`ASRV`/`RORV`, `CLZ`, `RBIT`, `REV`, and in 32 bits `RORV`,
  `REV` and `REV16`
- `CSEL`/`CSINC` (so `CSET`)
- `LDR`/`STR` of 8, 16, 32 and 64 bits, unsigned offset scaled by the width,
  and `LDUR`/`STUR` of the same widths; the narrow loads fill with zeros
- `LDAR`/`STLR`, and `SWPAL`, `CASAL`, `LDADDAL`, `LDCLRAL`, `LDEORAL`,
  `LDSETAL` and signed and unsigned `LDMAXAL`/`LDMINAL`, of every width, as one
  thread sees them
- `LDP`/`STP`, 64-bit, signed offset, pre-index and post-index (imm7
  scaled by 8), so `stp x29, x30, [sp, #-16]!` and `ldp x29, x30, [sp],
  #16`; the CONSTRAINED UNPREDICTABLE encodings (writeback onto `Rt` or
  `Rt2`, `LDP` into one register twice) do not decode
- `B`, `BL`, `RET`, `BR`, `BLR`
- `NOP`, `YIELD` and `DMB ISH`, which change nothing that one thread sees
- `ADDS`/`SUBS`, immediate and register (LSL only), which set NZCV;
  `CMP` and `CMN` are these with `Rd = 31`
- `AND`/`ORR`/`EOR`/`ANDS`, shifted register (LSL only); `MOV Xd, Xm`
  is `ORR Xd, XZR, Xm` and `TST` is `ANDS` with `Rd = 31`; also `ORN`, so
  `MVN`
- `B.cond` (all sixteen condition codes), `CBZ`/`CBNZ`, `TBZ`/`TBNZ`
- `AND`/`ORR`/`EOR`/`ANDS`, immediate: any 64-bit bitmask immediate
  (`and x0, x1, #0xff`, `mov x0, #0x5555555555555555`, `tst x1, #0xf0`);
  encodings that name no mask do not decode
- `ADD`/`SUB`/`ADDS`/`SUBS`, extended register: `Rm` zero- or
  sign-extended from a byte, halfword, word or doubleword, then shifted
  left by 0 to 4 (so `add x0, x1, w2, sxtw #3` and `add sp, sp, x1`)

- In double and single precision: `FADD`, `FSUB`, `FMUL`, `FDIV`, `FMADD`,
  `FMAX`/`FMIN`, `FMAXNM`/`FMINNM`, `FABS`, `FNEG`, `FSQRT`,
  `FRINTN`/`FRINTP`/`FRINTM`/`FRINTZ`/`FRINTA`, `FCMP` of two registers,
  `FCVT` between the two, `FMOV` to and from a general register, and
  `FCVTZS`/`FCVTZU`/`SCVTF`/`UCVTF` with W and X registers
- `CNT Vd.8B`, `ADDV Bd, Vn.8B` and `UMOV Wd, Vn.B[0]`, which together count
  the bits of a register

State: NZCV, 31 general-purpose registers, 32 vector registers of 128 bits, SP,
PC, and two partial maps:
`code`, keyed by 4-aligned instruction addresses, and `mem`, whose 64-bit words
are keyed by 8-aligned addresses. An access of any width and alignment reads or
writes its bytes in the words that hold them. `step` yields `none` on a fetch
miss or an undecodable word; no faults are modelled. An LDR from an unmapped address reads as zero.

Floating point (`A64/Float.lean`) is exact arithmetic on integers, rounded once,
as FPCR = 0 asks for: to nearest with ties to even, with subnormal numbers, and
with the NaN of an operand handed on (a signaling one first, and made quiet). A
result clears the bits of its register above the number. FPSR, which collects
the inexact, underflow and other flags, isn't part of the state, and no other
FPCR is modelled.

`RET` and the effective addresses of loads and stores follow Linux user mode,
where the top byte of a user address is a tag that the processor drops: with
bit 55 of the address clear, bits 63 to 56 are zero. With bit 55 set the
address is not a user address and stays as it is (hardware then faults on the
fetch or access). A system that turns address tags off keeps the byte, and
this model does not cover that. A pair with base writeback accesses memory at
the untagged address while the base register keeps its tag.

Register 31 means what real A64 says for each field. It is SP as the base
of every load and store, as `Rd` or `Rn` of `ADD`/`SUB` immediate or extended
register (so `MOV` to and from SP), as `Rn` of `ADDS`/`SUBS` immediate or
extended register (so `CMP SP, #n`), and as `Rd` of `AND`/`ORR`/`EOR`
immediate (so `and sp, x1, #0xfffffffffffffff0`). Everywhere else it is XZR: reads
yield zero and writes are discarded. An SP that is not 16-byte aligned is
not checked; hardware faults on a load or store through one.

Out of scope: other 32-bit variants, shifted-register
forms beyond LSL, the inverted logical forms `BIC`, `EON` and `BICS`,
other loads and stores (`LDNP`/`STNP`, sign-extending loads, register
offsets, pre- and post-index `LDR`/`STR`), exclusive loads and stores and
`CLREX` (the state has no monitor), other orderings of the atomic forms, the
rest of the system instructions, floating point in half precision and on
vectors, `FMSUB`, `FNMADD`, `FCSEL`, `FCMPE` and the other floating-point and
SIMD forms not listed above, and faults, including
the SP alignment fault and that of an atomic form at an unaligned address.

## Encodings

The field layouts follow the A64 encoding space. Test anchors are in
`test/A64Test/Anchors.lean`. The forms in scope also match instructions
assembled with llvm-mc (LLVM, Apache 2.0 WITH LLVM-exception), used only as
a check. No specification text is copied.

## Building and testing

With elan and the pinned toolchain:

    lake build

The tests are Lean theorems: the anchors, encode/decode round-trips for
every form, and execution sequences with hand-computed results — checked
when `A64Test` builds, in the style of x86-model's example library.

## Co-simulation

`test/hardware/` replays 40 single instructions recorded on one ARM64
processor under Linux, whenever `A64Test` builds.

A larger run takes 2000 cases of each of the model's instructions, with
operands and states from a fixed seed (`test/hardware/inputs.py`), records
them on the ARM64 Linux machine it is on and compares every state after them:

    python3 -B .github/scripts/model_hardware.py arm64

It fails if an instruction of the model has no case, and it plants a wrong
rule in the model, which the comparison has to find. CI runs it on a hosted
ARM64 runner when the model changes (`.github/workflows/model-hardware.yml`).
FPSR is recorded and not compared.
The cases stay inside the model's scope: no faults, except the one of a branch
to where nothing is mapped. Plain loads and stores also go to unaligned
addresses, and the atomic ones only to aligned ones. An instruction that this
model does not have is not compared.

A comparison with Sail-arm is not done yet. Tracked in #7.
