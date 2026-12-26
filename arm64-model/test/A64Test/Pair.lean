-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0

import A64
import A64Test.Execute
import A64Test.SP

namespace A64Test

/-! `LDP` and `STP`, 64-bit. Anchor words were assembled with clang (`-arch
arm64`) on Apple silicon and read back with `otool -tV`; the comment gives
the assembly. Expected values in the execution tests were worked out by
hand from `A64/Exec.lean`. -/

open A64

-- stp x29, x30, [sp, #-16]!
theorem stpPreAnchor : encode (.stp 29 30 31 3 0x7E) = 0xA9BF7BFD := by decide
-- ldp x29, x30, [sp], #16
theorem ldpPostAnchor : encode (.ldp 29 30 31 1 2) = 0xA8C17BFD := by decide
-- stp x0, x1, [sp]
theorem stpOffAnchor : encode (.stp 0 1 31 2 0) = 0xA90007E0 := by decide
-- ldp x2, x3, [sp, #8]
theorem ldpOffAnchor : encode (.ldp 2 3 31 2 1) = 0xA9408FE2 := by decide
-- stp x19, x20, [sp, #504]
theorem stpMaxAnchor : encode (.stp 19 20 31 2 0x3F) = 0xA91FD3F3 := by decide
-- ldp x0, x1, [x2, #-512]
theorem ldpMinAnchor : encode (.ldp 0 1 2 2 0x40) = 0xA9600440 := by decide
-- stp xzr, xzr, [sp, #-32]!
theorem stpXzrAnchor : encode (.stp 31 31 31 3 0x7C) = 0xA9BE7FFF := by decide
-- ldp x0, xzr, [x1], #-8
theorem ldpXzrAnchor : encode (.ldp 0 31 1 1 0x7F) = 0xA8FFFC20 := by decide

theorem stpPreDecodes : decode 0xA9BF7BFD = some (.stp 29 30 31 3 0x7E) := by decide
theorem ldpPostDecodes : decode 0xA8C17BFD = some (.ldp 29 30 31 1 2) := by decide
theorem ldpMinDecodes : decode 0xA9600440 = some (.ldp 0 1 2 2 0x40) := by decide
theorem ldpXzrDecodes : decode 0xA8FFFC20 = some (.ldp 0 31 1 1 0x7F) := by decide

theorem stpRoundTrip : decode (encode (.stp 30 31 5 1 0x41)) = some (.stp 30 31 5 1 0x41) := by
  decide
theorem ldpRoundTrip : decode (encode (.ldp 7 8 31 3 0x3F)) = some (.ldp 7 8 31 3 0x3F) := by
  decide

-- Out of scope: LDNP (idx = 0), 32-bit LDP, LDPSW.
theorem ldnpIsNone : decode 0xA84007E0 = none := by decide -- ldnp x0, x1, [sp]
theorem ldp32IsNone : decode 0x294007E0 = none := by decide -- ldp w0, w1, [sp]
theorem ldpswIsNone : decode 0x694007E0 = none := by decide -- ldpsw x0, x1, [sp]
-- CONSTRAINED UNPREDICTABLE: post-index LDP into its own base, pre-index
-- STP from its own base, and LDP into one register twice.
theorem ldpWbackOverlapIsNone : decode (encode (.ldp 1 2 1 1 2)) = none := by decide
theorem stpWbackOverlapIsNone : decode (encode (.stp 0 1 1 3 2)) = none := by decide
theorem ldpSameRegIsNone : decode (encode (.ldp 3 3 31 2 0)) = none := by decide
-- With no writeback, Rt = Rn is fine; with writeback, SP as Rn is too.
theorem ldpOffsetOverlapDecodes : decode (encode (.ldp 1 2 1 2 0)) = some (.ldp 1 2 1 2 0) := by
  decide

-- A prologue and epilogue: SP = 0x1000, X29 = 0xAA, X30 = 0xBB.
--   STP X29, X30, [SP, #-16]!   SP = 0xFF0, mem 0xFF0 = 0xAA, 0xFF8 = 0xBB
--   MOVZ X29, #0; MOVZ X30, #0
--   LDP X29, X30, [SP], #16     X29 = 0xAA, X30 = 0xBB, SP = 0x1000
def frame2 : State :=
  spSt 0x1000 |> withReg 29 0xAA |> withReg 30 0xBB
  |> withCode 0 (encode (.stp 29 30 31 3 0x7E))
  |> withCode 4 (encode (.movZ 29 0 0))
  |> withCode 8 (encode (.movZ 30 0 0))
  |> withCode 12 (encode (.ldp 29 30 31 1 2))

theorem prologueEpilogue :
    check (runN 4 frame2) (fun s => s.sp == 0x1000 && readReg s 29 == 0xAA
      && readReg s 30 == 0xBB && s.mem 0xFF0 == some 0xAA && s.mem 0xFF8 == some 0xBB) = true :=
  by decide

-- Signed offset leaves the base alone: STP X1, X2, [SP, #16] with SP = 0x100.
theorem stpOffsetNoWriteback :
    check (runN 1 (spSt 0x100 |> withReg 1 7 |> withReg 2 9
        |> withCode 0 (encode (.stp 1 2 31 2 2))))
      (fun s => s.sp == 0x100 && s.mem 0x110 == some 7 && s.mem 0x118 == some 9) = true := by
  decide

-- Post-index loads from the old base: LDP X1, X2, [X3], #-16 with X3 = 0x40.
theorem ldpPostUsesOldBase :
    check (runN 1 ((initSt 0) |> withReg 3 0x40 |> withMem 0x40 5 |> withMem 0x48 6
        |> withMem 0x30 99 |> withCode 0 (encode (.ldp 1 2 3 1 0x7E))))
      (fun s => readReg s 1 == 5 && readReg s 2 == 6 && readReg s 3 == 0x30) = true := by decide

-- A tagged base is looked up without its top byte; post-index writeback adds
-- to the tagged base, so the base keeps its tag.
theorem stpPostWritebackKeepsTag :
    check (runN 1 ((initSt 0) |> withReg 3 0x2A00300000001000
        |> withReg 1 7 |> withReg 2 9
        |> withCode 0 (encode (.stp 1 2 3 1 2))))
      (fun s => s.mem 0x300000001000 == some 7 && s.mem 0x300000001008 == some 9
        && readReg s 3 == 0x2A00300000001010) = true := by decide

theorem ldpDropsBaseTag :
    check (runN 1 ((initSt 0) |> withReg 3 0x2A00300000001000
        |> withMem 0x300000001000 5 |> withMem 0x300000001008 6
        |> withCode 0 (encode (.ldp 1 2 3 2 0))))
      (fun s => readReg s 1 == 5 && readReg s 2 == 6
        && readReg s 3 == 0x2A00300000001000) = true := by decide

-- STP XZR stores zeros; LDP into XZR discards.
theorem stpXzrStoresZero :
    check (runN 1 (spSt 0x200 |> withMem 0x1E0 1 |> withMem 0x1E8 1
        |> withCode 0 (encode (.stp 31 31 31 3 0x7C))))
      (fun s => s.sp == 0x1E0 && s.mem 0x1E0 == some 0 && s.mem 0x1E8 == some 0) = true := by
  decide

end A64Test
