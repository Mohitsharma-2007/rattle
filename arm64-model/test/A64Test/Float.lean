-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0

import A64
import A64Test.Execute
import A64Test.Flags

namespace A64Test

/-! Floating point: the words of the instructions, and results worked out by hand. -/

open A64

/-- Words that clang's assembler gave for the text beside them, and the instructions they are. -/
def floats : List (BitVec 32 × Instr) := [
  (0x1E232841, .fadd false 1 2 3), -- fadd s1, s2, s3
  (0x1E7D3BDF, .fsub true 31 30 29), -- fsub d31, d30, d29
  (0x1E630841, .fmul true 1 2 3), -- fmul d1, d2, d3
  (0x1E3F1841, .fdiv false 1 2 31), -- fdiv s1, s2, s31
  (0x1E634841, .fmax true 1 2 3), -- fmax d1, d2, d3
  (0x1E235841, .fmin false 1 2 3), -- fmin s1, s2, s3
  (0x1E236841, .fmaxnm false 1 2 3), -- fmaxnm s1, s2, s3
  (0x1E637841, .fminnm true 1 2 3), -- fminnm d1, d2, d3
  (0x1F431041, .fmadd true 1 2 3 4), -- fmadd d1, d2, d3, d4
  (0x1F037C41, .fmadd false 1 2 3 31), -- fmadd s1, s2, s3, s31
  (0x1E60C041, .fabs true 1 2), -- fabs d1, d2
  (0x1E214041, .fneg false 1 2), -- fneg s1, s2
  (0x1E61C041, .fsqrt true 1 2), -- fsqrt d1, d2
  (0x1E244041, .frintn false 1 2), -- frintn s1, s2
  (0x1E64C041, .frintp true 1 2), -- frintp d1, d2
  (0x1E254041, .frintm false 1 2), -- frintm s1, s2
  (0x1E65C041, .frintz true 1 2), -- frintz d1, d2
  (0x1E264041, .frinta false 1 2), -- frinta s1, s2
  (0x1E622020, .fcmp true 1 2), -- fcmp d1, d2
  (0x1E2023E0, .fcmp false 31 0), -- fcmp s31, s0
  (0x1E22C041, .fcvt true 1 2), -- fcvt d1, s2
  (0x1E624041, .fcvt false 1 2), -- fcvt s1, d2
  (0x9E670041, .fmovTo true 1 2), -- fmov d1, x2
  (0x1E2703E1, .fmovTo false 1 31), -- fmov s1, wzr
  (0x9E660041, .fmovFrom true 1 2), -- fmov x1, d2
  (0x1E260041, .fmovFrom false 1 2), -- fmov w1, s2
  (0x9E780041, .fcvtzs true true 1 2), -- fcvtzs x1, d2
  (0x1E780041, .fcvtzs false true 1 2), -- fcvtzs w1, d2
  (0x9E390041, .fcvtzu true false 1 2), -- fcvtzu x1, s2
  (0x1E390041, .fcvtzu false false 1 2), -- fcvtzu w1, s2
  (0x1E620041, .scvtf false true 1 2), -- scvtf d1, w2
  (0x9E220041, .scvtf true false 1 2), -- scvtf s1, x2
  (0x9E630041, .ucvtf true true 1 2), -- ucvtf d1, x2
  (0x1E230041, .ucvtf false false 1 2), -- ucvtf s1, w2
  (0x0E205841, .cnt 1 2), -- cnt v1.8b, v2.8b
  (0x0E31B841, .addv 1 2), -- addv b1, v2.8b
  (0x0E013C41, .umov 1 2)] -- umov w1, v2.b[0]

theorem floatsDecode : floats.all (fun (w, i) => decode w == some i) = true := by decide
theorem floatsEncode : floats.all (fun (w, i) => encode i == w) = true := by decide

/-- V0 after one instruction on V1, V2 and V3, whose bits above the number are all set: they have to go. -/
def v0 (i : Instr) (a : Nat) (b : Nat := 0) (c : Nat := 0) (bits : Nat := 64) : Option Nat :=
  let above := 2 ^ 128 - 2 ^ bits
  let number := fun r : Fin 32 => if r == 1 then a else if r == 2 then b else if r == 3 then c else 0
  let s := { (initSt 0) with vregs := fun r => BitVec.ofNat 128 (above + number r) }
  (step (withCode 0 (encode i) s)).map fun s => (s.vregs 0).toNat

/-- X0 after one instruction on V1. -/
def toX0 (i : Instr) (a : Nat) : Option Word :=
  (step (withCode 0 (encode i) { initSt 0 with vregs := fun _ => BitVec.ofNat 128 a })).map (readReg · 0)

-- 1 + 2^-53 is halfway to the next double, and goes to the even one; a little more goes up.
theorem faddTiesToEven : v0 (.fadd true 0 1 2) 0x3FF0000000000000 0x3CA0000000000000 =
    some 0x3FF0000000000000 := by decide +kernel
theorem faddAboveTheTie : v0 (.fadd true 0 1 2) 0x3FF0000000000000 0x3CA0000000000001 =
    some 0x3FF0000000000001 := by decide +kernel
theorem faddOverflows : v0 (.fadd false 0 1 2) 0x7F7FFFFF 0x7F7FFFFF 0 32 = some 0x7F800000 := by decide +kernel
theorem fsubCancelsToPlusZero : v0 (.fsub false 0 1 2) 0xBF800000 0xBF800000 0 32 = some 0 := by decide +kernel
-- The smallest number, halved: a tie that goes to zero, and keeps its sign.
theorem fmulUnderflows : v0 (.fmul true 0 1 2) 0x8000000000000001 0x3FE0000000000000 =
    some 0x8000000000000000 := by decide +kernel
theorem fdivOneThird : v0 (.fdiv false 0 1 2) 0x3F800000 0x40400000 0 32 = some 0x3EAAAAAB := by decide +kernel
theorem fdivByZero : v0 (.fdiv false 0 1 2) 0xBF800000 0 0 32 = some 0xFF800000 := by decide +kernel
theorem fdivZeroByZero : v0 (.fdiv false 0 1 2) 0 0 0 32 = some 0x7FC00000 := by decide +kernel
theorem fsqrtOfTwo : v0 (.fsqrt true 0 1) 0x4000000000000000 = some 0x3FF6A09E667F3BCD := by decide +kernel
theorem fsqrtOfMinusZero : v0 (.fsqrt true 0 1) 0x8000000000000000 = some 0x8000000000000000 := by
  decide +kernel

-- (1 + 2^-23)^2 - (1 + 2^-22) = 2^-46, which a product rounded first would lose.
theorem fmaddRoundsOnce : v0 (.fmadd false 0 1 2 3) 0x3F800001 0x3F800001 0xBF800002 32 = some 0x28800000 := by
  decide +kernel

-- A signaling NaN comes first, and gets quiet; then the first quiet one.
theorem nanSignalingFirst : v0 (.fadd false 0 1 2) 0x7FC00001 0xFF800002 0 32 = some 0xFFC00002 := by
  decide +kernel
theorem nanFirstOfTwo : v0 (.fadd false 0 1 2) 0x7FC00001 0xFFC00002 0 32 = some 0x7FC00001 := by decide +kernel
theorem fmaxWithNan : v0 (.fmax false 0 1 2) 0x3F800000 0x7FC00001 0 32 = some 0x7FC00001 := by decide +kernel
theorem fmaxnmDropsNan : v0 (.fmaxnm false 0 1 2) 0x3F800000 0x7FC00001 0 32 = some 0x3F800000 := by
  decide +kernel
theorem fminOfZeros : v0 (.fmin false 0 1 2) 0 0x80000000 0 32 = some 0x80000000 := by decide +kernel
theorem fnegOfNan : v0 (.fneg false 0 1) 0x7F800001 0 0 32 = some 0xFF800001 := by decide +kernel

-- 2.5 and -2.5 in each direction.
theorem frintnEven : v0 (.frintn false 0 1) 0x40200000 0 0 32 = some 0x40000000 := by decide +kernel
theorem frintaAway : v0 (.frinta false 0 1) 0x40200000 0 0 32 = some 0x40400000 := by decide +kernel
theorem frintpUp : v0 (.frintp false 0 1) 0xC0200000 0 0 32 = some 0xC0000000 := by decide +kernel
theorem frintmDown : v0 (.frintm false 0 1) 0xC0200000 0 0 32 = some 0xC0400000 := by decide +kernel
theorem frintzToZero : v0 (.frintz false 0 1) 0xBF000000 0 0 32 = some 0x80000000 := by decide +kernel

/-- N, Z, C and V after a comparison, as one digit. -/
def flagsOf (a b : Nat) : Option Nat :=
  let s := { (initSt 0) with vregs := fun r : Fin 32 => BitVec.ofNat 128 (bif r == 1 then a else b) }
  (step (withCode 0 (encode (.fcmp true 1 2)) s)).map fun s =>
      8 * s.flags.n.toNat + 4 * s.flags.z.toNat + 2 * s.flags.c.toNat + s.flags.v.toNat

theorem fcmpLess : flagsOf 0xBFF0000000000000 0x3FF0000000000000 = some 8 := by decide +kernel
theorem fcmpZeros : flagsOf 0 0x8000000000000000 = some 6 := by decide +kernel
theorem fcmpGreater : flagsOf 0x7FF0000000000000 0 = some 2 := by decide +kernel
theorem fcmpUnordered : flagsOf 0x7FF8000000000000 0 = some 3 := by decide +kernel

theorem fcvtWidens : v0 (.fcvt true 0 1) 0x00000001 0 0 32 = some 0x36A0000000000000 := by decide +kernel
theorem fcvtNarrowsNan : v0 (.fcvt false 0 1) 0xFFF0000020000000 = some 0xFFC00001 := by decide +kernel

theorem fcvtzsSaturates : toX0 (.fcvtzs false true 0 1) 0xC1F0000000000000 = some 0x80000000 := by decide +kernel
theorem fcvtzuOfNegative : toX0 (.fcvtzu true true 0 1) 0xBFF0000000000000 = some 0 := by decide +kernel
theorem fcvtzsOfNan : toX0 (.fcvtzs true true 0 1) 0x7FF8000000000000 = some 0 := by decide +kernel

/-- V0 after one instruction on X1. -/
def fromX1 (i : Instr) (x : Word) : Option Nat :=
  (step (withCode 0 (encode i) (withReg 1 x (initSt 0)))).map fun s => (s.vregs 0).toNat

-- 2^24 + 1 lies between two floats.
theorem ucvtfTies : fromX1 (.ucvtf true false 0 1) 0x1000001 = some 0x4B800000 := by decide +kernel
theorem scvtfReadsW : fromX1 (.scvtf false true 0 1) 0x7FFFFFFFFFFFFFFF = some 0xBFF0000000000000 := by
  decide +kernel

theorem cntPerByte : v0 (.cnt 0 1) 0xFF01000000000003 = some 0x0801000000000002 := by decide +kernel
theorem addvSums : v0 (.addv 0 1) 0x0801000000000002 = some 11 := by decide +kernel
theorem umovByte : toX0 (.umov 0 1) 0x1234 = some 0x34 := by decide +kernel

end A64Test
