-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0

import A64
import A64Test.Execute
import A64Test.SP

namespace A64Test

/-! The forms that a compiler for ARM64 writes beyond the first cut: constants, arithmetic, bits, loads
and stores of every width, atomics and branches to a register. -/

open A64

/-- Words that clang's assembler gave for the text beside them, and the instructions they are. -/
def emitted : List (BitVec 32 × Instr) := [
  (0x92C24683, .movN 3 4660 2), -- movn x3, #4660, lsl #32
  (0x9140043F, .addImmHigh 31 1 1), -- add sp, x1, #1, lsl #12
  (0xD17FFFE0, .subImmHigh 0 31 4095), -- sub x0, sp, #4095, lsl #12
  (0x30FFFFE5, .adr 5 0x1FFFFD), -- adr x5, . - 3
  (0x9A030041, .adc 1 2 3), -- adc x1, x2, x3
  (0xBA030041, .adcs 1 2 3), -- adcs x1, x2, x3
  (0xDA030041, .sbc 1 2 3), -- sbc x1, x2, x3
  (0xFA030041, .sbcs 1 2 3), -- sbcs x1, x2, x3
  (0xAA2803E7, .ornReg 7 31 8 0), -- mvn x7, x8
  (0xAA281527, .ornReg 7 9 8 5), -- orn x7, x9, x8, lsl #5
  (0x9AC32041, .lslv 1 2 3), -- lsl x1, x2, x3
  (0x9AC32441, .lsrv 1 2 3), -- lsr x1, x2, x3
  (0x9AC32841, .asrv 1 2 3), -- asr x1, x2, x3
  (0x9AC32C41, .rorv 1 2 3), -- ror x1, x2, x3
  (0x1AC32C41, .rorvW 1 2 3), -- ror w1, w2, w3
  (0xD3401C41, .ubfm 1 2 0 7), -- ubfx x1, x2, #0, #8
  (0xD37DF041, .ubfm 1 2 61 60), -- lsl x1, x2, #3
  (0x93407C41, .sbfm 1 2 0 31), -- sxtw x1, w2
  (0x937FFC41, .sbfm 1 2 63 63), -- asr x1, x2, #63
  (0x9B037C41, .madd 1 2 3 31), -- mul x1, x2, x3
  (0x9B039041, .msub 1 2 3 4), -- msub x1, x2, x3, x4
  (0x9BC37C41, .umulh 1 2 3), -- umulh x1, x2, x3
  (0x9B437C41, .smulh 1 2 3), -- smulh x1, x2, x3
  (0x9AC30841, .udiv 1 2 3), -- udiv x1, x2, x3
  (0x9AC30C41, .sdiv 1 2 3), -- sdiv x1, x2, x3
  (0xDAC01041, .clz 1 2), -- clz x1, x2
  (0xDAC00041, .rbit 1 2), -- rbit x1, x2
  (0xDAC00C41, .rev 1 2), -- rev x1, x2
  (0x5AC00841, .revW 1 2), -- rev w1, w2
  (0x5AC00441, .rev16W 1 2), -- rev16 w1, w2
  (0x9A83B041, .csel 1 2 3 11), -- csel x1, x2, x3, lt
  (0x9A9F17E1, .csinc 1 31 31 1), -- cset x1, eq
  (0x397FFC41, .ldrPart 0 1 2 4095), -- ldrb w1, [x2, #4095]
  (0x79400FE1, .ldrPart 1 1 31 3), -- ldrh w1, [sp, #6]
  (0xB9400441, .ldrPart 2 1 2 1), -- ldr w1, [x2, #4]
  (0x3900005F, .strPart 0 31 2 0), -- strb wzr, [x2]
  (0x79000441, .strPart 1 1 2 1), -- strh w1, [x2, #2]
  (0xB93FFC41, .strPart 2 1 2 4095), -- str w1, [x2, #16380]
  (0xF8500041, .ldur 3 1 2 256), -- ldur x1, [x2, #-256]
  (0x784013E1, .ldur 1 1 31 1), -- ldurh w1, [sp, #1]
  (0xF80FF041, .stur 3 1 2 255), -- stur x1, [x2, #255]
  (0x381FF041, .stur 0 1 2 511), -- sturb w1, [x2, #-1]
  (0xC8DFFC41, .ldar 3 1 2), -- ldar x1, [x2]
  (0x08DFFFE1, .ldar 0 1 31), -- ldarb w1, [sp]
  (0x889FFC41, .stlr 2 1 2), -- stlr w1, [x2]
  (0xF8E18062, .swpal 3 1 2 3), -- swpal x1, x2, [x3]
  (0x38E103E2, .ldaddal 0 1 2 31), -- ldaddalb w1, w2, [sp]
  (0x78E11062, .ldclral 1 1 2 3), -- ldclralh w1, w2, [x3]
  (0xB8E12062, .ldeoral 2 1 2 3), -- ldeoral w1, w2, [x3]
  (0xF8E13062, .ldsetal 3 1 2 3), -- ldsetal x1, x2, [x3]
  (0xF8E14062, .ldsmaxal 3 1 2 3), -- ldsmaxal x1, x2, [x3]
  (0x38E15062, .ldsminal 0 1 2 3), -- ldsminalb w1, w2, [x3]
  (0xB8E16062, .ldumaxal 2 1 2 3), -- ldumaxal w1, w2, [x3]
  (0x78E17062, .lduminal 1 1 2 3), -- lduminalh w1, w2, [x3]
  (0xC8E1FC62, .casal 3 1 2 3), -- casal x1, x2, [x3]
  (0x08E1FFE2, .casal 0 1 2 31), -- casalb w1, w2, [sp]
  (0xD61F0200, .br 16), -- br x16
  (0xD63F0120, .blr 9), -- blr x9
  (0xD503201F, .nop), -- nop
  (0xD503203F, .yield), -- yield
  (0xD5033BBF, .dmbIsh)] -- dmb ish

theorem emittedEncode : (emitted.all fun (word, i) => encode i == word) = true := by decide
theorem emittedDecode : (emitted.all fun (word, i) => decode word == some i) = true := by decide

/-- X0 after one instruction that reads X1, X2, X3 and the flags. -/
def x0 (i : Instr) (x1 x2 x3 : Word) (flags : Flags := {}) : Option Word :=
  (step { (initSt 0 |> withReg 1 x1 |> withReg 2 x2 |> withReg 3 x3 |> withCode 0 (encode i)) with
    flags := flags }).map (readReg · 0)

-- The quotient that does not fit, division by zero, and rounding toward zero.
theorem sdivOverflows : x0 (.sdiv 0 1 2) 0x8000000000000000 (-1) 0 = some 0x8000000000000000 := by decide
theorem sdivByZero : x0 (.sdiv 0 1 2) 5 0 0 = some 0 := by decide
theorem sdivRounds : x0 (.sdiv 0 1 2) (-7) 2 0 = some (-3) := by decide
theorem udivByZero : x0 (.udiv 0 1 2) 5 0 0 = some 0 := by decide
theorem smulhNegative : x0 (.smulh 0 1 2) (-1) 1 0 = some (-1) := by decide
theorem umulhLargest : x0 (.umulh 0 1 2) (-1) (-1) 0 = some (-2) := by decide
theorem msubSubtracts : x0 (.msub 0 1 2 3) 3 4 20 = some 8 := by decide

theorem adcAddsCarry : x0 (.adc 0 1 2) 1 2 0 { c := true } = some 4 := by decide
theorem sbcTakesBorrow : x0 (.sbc 0 1 2) 5 2 0 = some 2 := by decide
theorem movnComplements : x0 (.movN 0 0xFFFF 0) 0 0 0 = some 0xFFFFFFFFFFFF0000 := by decide
theorem adrGoesBack : x0 (.adr 0 0x1FFFFF) 0 0 0 = some (-1) := by decide

-- A field from the middle, a field to the middle, and the copies of its highest bit.
theorem ubfmDown : x0 (.ubfm 0 1 8 15) 0xAABBCC 0 0 = some 0xBB := by decide
theorem ubfmUp : x0 (.ubfm 0 1 60 7) 0xABC 0 0 = some 0xBC0 := by decide
theorem sbfmDown : x0 (.sbfm 0 1 8 15) 0xAABBCC 0 0 = some 0xFFFFFFFFFFFFFFBB := by decide
theorem sbfmUp : x0 (.sbfm 0 1 60 7) 0xABC 0 0 = some 0xFFFFFFFFFFFFFBC0 := by decide

theorem shiftCountWraps : x0 (.lslv 0 1 2) 1 65 0 = some 2 := by decide
theorem rorvWClearsUpper : x0 (.rorvW 0 1 2) 0xFFFFFFFF00000001 33 0 = some 0x80000000 := by decide
theorem clzOfZero : x0 (.clz 0 1) 0 0 0 = some 64 := by decide
theorem clzOfOne : x0 (.clz 0 1) 1 0 0 = some 63 := by decide
set_option maxRecDepth 1000 in
theorem rbitOfOne : x0 (.rbit 0 1) 1 0 0 = some 0x8000000000000000 := by decide
theorem revBytes : x0 (.rev 0 1) 0x0102030405060708 0 0 = some 0x0807060504030201 := by decide
theorem revWBytes : x0 (.revW 0 1) 0x0102030405060708 0 0 = some 0x08070605 := by decide
theorem rev16WBytes : x0 (.rev16W 0 1) 0x0102030405060708 0 0 = some 0x06050807 := by decide
theorem csincOtherwise : x0 (.csinc 0 1 2 0) 7 9 0 = some 10 := by decide
theorem csincHolds : x0 (.csinc 0 1 2 0) 7 9 0 { z := true } = some 7 := by decide

/-- Two words in memory, X1 at the first, X2 an operand; then one instruction. -/
def inMemory (i : Instr) (x2 : Word) : Option (Word × Option Word × Option Word) :=
  (step (initSt 0 |> withReg 1 0x1000 |> withReg 2 x2 |> withMem 0x1000 0x1122334455667788
    |> withMem 0x1008 0x99AABBCCDDEEFF00 |> withCode 0 (encode i))).map
    fun s => (readReg s 0, s.mem 0x1000, s.mem 0x1008)

-- A load and a store that cross from one word into the next.
theorem ldurCrosses : inMemory (.ldur 3 0 1 4) 0 =
    some (0xDDEEFF0011223344, some 0x1122334455667788, some 0x99AABBCCDDEEFF00) := by decide
theorem sturCrosses : inMemory (.stur 3 2 1 4) 0xA1A2A3A4A5A6A7A8 =
    some (0, some 0xA5A6A7A855667788, some 0x99AABBCCA1A2A3A4) := by decide
theorem ldrhReads : inMemory (.ldrPart 1 0 1 1) 0 =
    some (0x5566, some 0x1122334455667788, some 0x99AABBCCDDEEFF00) := by decide
theorem strbWrites : inMemory (.strPart 0 2 1 7) 0xFFF =
    some (0, some 0xFF22334455667788, some 0x99AABBCCDDEEFF00) := by decide

-- The sum stays in its byte; 0x88 is negative as a signed byte and large as an unsigned one.
theorem ldaddalbWraps : inMemory (.ldaddal 0 2 0 1) 0x179 =
    some (0x88, some 0x1122334455667701, some 0x99AABBCCDDEEFF00) := by decide
theorem ldsmaxalbSigned : inMemory (.ldsmaxal 0 2 0 1) 1 =
    some (0x88, some 0x1122334455667701, some 0x99AABBCCDDEEFF00) := by decide
theorem ldumaxalbUnsigned : inMemory (.ldumaxal 0 2 0 1) 1 =
    some (0x88, some 0x1122334455667788, some 0x99AABBCCDDEEFF00) := by decide

-- CASAL compares X0, which is zero, or X2 with the low halfword, and stores X1, the address.
theorem casalFails : inMemory (.casal 1 0 1 1) 0 =
    some (0x7788, some 0x1122334455667788, some 0x99AABBCCDDEEFF00) := by decide
theorem casalStores : inMemory (.casal 1 2 1 1) 0xF7788 =
    some (0, some 0x1122334455661000, some 0x99AABBCCDDEEFF00) := by decide

theorem blrReadsBeforeItWrites :
    (step (initSt 0x100 |> withReg 30 0x2000 |> withCode 0x100 (encode (.blr 30)))).map
      (fun s => (s.pc, readReg s 30)) = some (0x2000, 0x104) := by decide

end A64Test
