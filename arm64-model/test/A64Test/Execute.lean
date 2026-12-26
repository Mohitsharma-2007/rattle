-- Copyright 2026 Liam Harris
-- SPDX-License-Identifier: Apache-2.0

import A64

namespace A64Test

/-! Execution tests with hand-computed results, over small programs in the
`code` map. Every expected value here was worked out by hand from the
semantics in `A64/Exec.lean`; see the comments on each program. -/

open A64

def noCode : Nat → Option (BitVec 32) := fun _ => none
def noMem : Nat → Option Word := fun _ => none

def initSt (pc : Nat) : State :=
  { regs := fun _ => 0, sp := 0, pc := BitVec.ofNat 64 pc, code := noCode, mem := noMem }

/-- Place an instruction word at a code address. State is last so the
`|>` pipeline in the programs below reads in order. -/
def withCode (addr : Nat) (w : BitVec 32) (s : State) : State :=
  { s with code := fun a => if a == addr then some w else s.code a }

/-- Place a word at a data address. -/
def withMem (addr : Nat) (w : Word) (s : State) : State :=
  { s with mem := fun a => if a == addr then some w else s.mem a }

/-- Run `n` steps; `false` if any step yields `none` (fetch miss or
undecodable word). -/
def check (r : Option State) (f : State → Bool) : Bool :=
  match r with
  | none => false
  | some s => f s

def isNone (r : Option State) : Bool :=
  match r with
  | none => true
  | some _ => false

def runN (n : Nat) (s : State) : Option State :=
  (List.range n).foldl (fun acc _ => acc >>= step) (some s)

-- MOVZ X1, #10 then ADD X0, X1, #5: X1 = 10, X0 = 15, PC ends at 8.
def s1 : State :=
  (initSt 0)
  |> withCode 0 (encode (.movZ 1 10 0))
  |> withCode 4 (encode (.addImm 0 1 5))

theorem movzThenAddImm :
    check (runN 2 s1) (fun s => (readReg s 1 == 10) && (readReg s 0 == 15) && (s.pc == 8)) =
      true := by decide

-- MOVZ X1, #10; MOVZ X2, #3; SUB X0, X1, X2: X0 = 7, PC ends at 12.
def s2 : State :=
  (initSt 0)
  |> withCode 0 (encode (.movZ 1 10 0))
  |> withCode 4 (encode (.movZ 2 3 0))
  |> withCode 8 (encode (.subReg 0 1 2 0))

theorem subRegTest :
    check (runN 3 s2) (fun s => (readReg s 0 == 7) && (s.pc == 12)) = true := by decide

-- MOVZ X0, #1 then MOVK X0, #0xABCD, LSL #16: X0 = 0xABCD0001.
def s3 : State :=
  (initSt 0)
  |> withCode 0 (encode (.movZ 0 1 0))
  |> withCode 4 (encode (.movK 0 0xABCD 1))

theorem movkInserts :
    check (runN 2 s3) (fun s => readReg s 0 == 0xABCD0001) = true := by decide

-- MOVZ X1, #0x10; LDR X0, [X1, #8]; STR X0, [X1, #16].
-- Addresses: 0x10 + 1*8 = 0x18 for the load, 0x10 + 2*8 = 0x20 for the
-- store; PC ends at 12.
def s4 : State :=
  (initSt 0)
  |> withCode 0 (encode (.movZ 1 0x10 0))
  |> withCode 4 (encode (.ldr 0 1 1))
  |> withMem 0x18 0xDEADBEEFCAFEBABE
  |> withCode 8 (encode (.str 0 1 2))

theorem ldrThenStr :
    check (runN 3 s4)
      (fun s => (readReg s 0 == 0xDEADBEEFCAFEBABE)
        && (s.mem 0x20 == some 0xDEADBEEFCAFEBABE) && (s.pc == 12)) = true := by decide

-- Tagged user addresses are looked up without their top byte; the base keeps
-- its tag. X1 = 0x2a00300000001000, so LDR X0, [X1] reads 0x300000001000.
theorem ldrDropsBaseTag :
    check (runN 1 ((writeReg (initSt 0) 1 0x2A00300000001000)
        |> withMem 0x300000001000 0xDEADBEEFCAFEBABE
        |> withCode 0 (encode (.ldr 0 1 0))))
      (fun s => readReg s 0 == 0xDEADBEEFCAFEBABE
        && readReg s 1 == 0x2A00300000001000) = true := by decide

theorem strDropsBaseTag :
    check (runN 1 ((writeReg (writeReg (initSt 0) 1 0x2A00300000001000) 2 0x123456789ABCDEF0)
        |> withCode 0 (encode (.str 2 1 0))))
      (fun s => s.mem 0x300000001000 == some 0x123456789ABCDEF0
        && readReg s 1 == 0x2A00300000001000) = true := by decide

-- With bit 55 set the address is not a user address and its bits stay.
theorem ldrKeepsKernelAddress :
    check (runN 1 ((writeReg (initSt 0) 1 0x2A80300000001000)
        |> withMem 0x2A80300000001000 7 |> withMem 0x0080300000001000 9
        |> withCode 0 (encode (.ldr 0 1 0))))
      (fun s => readReg s 0 == 7) = true := by decide

theorem strKeepsKernelAddress :
    check (runN 1 ((writeReg (writeReg (initSt 0) 1 0x2A80300000001000) 2 7)
        |> withMem 0x0080300000001000 9 |> withCode 0 (encode (.str 2 1 0))))
      (fun s => s.mem 0x2A80300000001000 == some 7
        && s.mem 0x0080300000001000 == some 9) = true := by decide

-- LDR X2, [X1, #800] from an unmapped address reads as zero (this cut's
-- stated choice; no faults are modelled yet).
def s5 : State :=
  (initSt 0)
  |> withCode 0 (encode (.movZ 1 0x10 0))
  |> withCode 4 (encode (.ldr 2 1 100))

theorem ldrUnmappedReadsZero :
    check (runN 2 s5) (fun s => readReg s 2 == 0) = true := by decide

-- MOVZ X31, #5 is discarded and X31 reads as zero, so ADD X0, X31, X31
-- (shifted register, where 31 is XZR) gives X0 = 0 even with SP = 100.
def s6 : State :=
  { initSt 0 with sp := 100 }
  |> withCode 0 (encode (.movZ 31 5 0))
  |> withCode 4 (encode (.addReg 0 31 31 0))

theorem xzrTest :
    check (runN 2 s6) (fun s => (readReg s 0 == 0) && (readReg s 31 == 0) && (s.sp == 100)) =
      true := by decide

-- BL #8 links X30 = 4 and branches to 8; RET X30 returns to 4.
def s7 : State :=
  (initSt 0)
  |> withCode 0 (encode (.bl 2))
  |> withCode 8 (encode (.ret 30))

theorem blThenRet :
    check (runN 2 s7) (fun s => (readReg s 30 == 4) && (s.pc == 4)) = true := by decide

-- RET drops the tag byte of a user address and leaves X30 as it was. With
-- bit 55 set the target is not a user address and keeps all its bits.
def retTo (target : Word) : State :=
  { (initSt 0 |> withCode 0 (encode (.ret 30))) with regs := fun _ => target }

theorem retDropsTag :
    check (runN 1 (retTo 0x2A00200000000808))
      (fun s => (s.pc == 0x0000200000000808) && (readReg s 30 == 0x2A00200000000808)) =
      true := by decide

theorem retDropsOnlyTopByte :
    check (runN 1 (retTo 0xFF7FFFFFFFFFFFFC)) (fun s => s.pc == 0x007FFFFFFFFFFFFC) = true := by
  decide

theorem retKeepsKernelAddress :
    check (runN 1 (retTo 0x2A80200000000808)) (fun s => s.pc == 0x2A80200000000808) = true := by
  decide

-- B #8 skips the instruction at 4 and runs the MOVZ at 8.
def s8 : State :=
  (initSt 0)
  |> withCode 0 (encode (.b 2))
  |> withCode 8 (encode (.movZ 0 7 0))

theorem bTakesBranch :
    check (runN 2 s8) (fun s => (readReg s 0 == 7) && (s.pc == 12)) = true := by decide

-- A negative imm26 branches backwards: at PC 8, imm26 = 2^26 - 1
-- sign-extends to -1, so the target is 8 - 4 = 4.
def s9 : State :=
  (initSt 8) |> withCode 8 (encode (.b 0x3FFFFFF))

theorem bBackward : check (runN 1 s9) (fun s => s.pc == 4) = true := by decide

-- An empty code map: the fetch misses and `step` yields none.
theorem fetchMissIsNone : isNone (step (initSt 0)) = true := by decide

-- A word that does not decode in this cut: `step` yields none.
def s10 : State := (initSt 0) |> withCode 0 0x00000000

theorem undecodedIsNone : isNone (step s10) = true := by decide

end A64Test
