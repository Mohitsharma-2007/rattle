-- Copyright 2026 Liam Harris
-- SPDX-License-Identifier: Apache-2.0
module

public section

namespace A64

/-! Machine state for the first A64 cut: 31 general-purpose registers with
XZR handling, SP, PC, and partial maps for code and data. The scope and the
choices this cut makes are in `../README.md`. -/

/-- A 64-bit machine word. -/
abbrev Word := BitVec 64

/-- The condition flags NZCV: negative, zero, carry, overflow. Only the
flag-setting instructions write them. -/
structure Flags where
  n : Bool := false
  z : Bool := false
  c : Bool := false
  v : Bool := false
  deriving DecidableEq

/-- Machine state.

`regs` holds X0..X31. What index 31 means depends on the field, as in
real A64: in most fields it is XZR, so a read yields zero and a write is
discarded (`readReg`, `writeReg`); in the fields that name SP (the base of
a load or store (single or pair), `Rd` and `Rn` of ADD and SUB immediate and extended
register, and `Rd` of AND, ORR and EOR immediate) it is `sp`
(`readRegSP`, `writeRegSP`). `regs 31` itself is never read.

`code` and `mem` are partial maps: `none` is an unmapped location. `code`
is keyed by 4-aligned instruction addresses and holds 32-bit instruction
words; `mem` is keyed by 8-aligned byte addresses and holds 64-bit
words, the lowest byte first (`byteAt` in `Exec.lean`). Code and data are
separate maps in this cut; one address space comes later.

`flags` is NZCV; it starts clear when a literal leaves it out.

`vregs` holds V0..V31, the registers of floating point; they start as zero
when a literal leaves them out. -/
structure State where
  regs : Fin 32 → Word
  sp : Word
  pc : Word
  code : Nat → Option (BitVec 32)
  mem : Nat → Option Word
  flags : Flags := {}
  vregs : Fin 32 → BitVec 128 := fun _ => 0

/-- Read a register. Index 31 is XZR: it reads as zero. -/
def readReg (s : State) (r : Fin 32) : Word :=
  if r.val == 31 then 0 else s.regs r

/-- Write a register. Writes to index 31 (XZR) are discarded. -/
def writeReg (s : State) (r : Fin 32) (w : Word) : State :=
  if r.val == 31 then s else { s with regs := fun i => if i = r then w else s.regs i }

/-- Read a register in a field where index 31 is SP. -/
def readRegSP (s : State) (r : Fin 32) : Word :=
  if r.val == 31 then s.sp else s.regs r

/-- Write a register in a field where index 31 is SP. -/
def writeRegSP (s : State) (r : Fin 32) (w : Word) : State :=
  if r.val == 31 then { s with sp := w } else writeReg s r w

/-- The low `bits` bits of a floating-point register. -/
def readFloat (s : State) (bits : Nat) (r : Fin 32) : Nat := (s.vregs r).toNat % (1 <<< bits)

/-- Write a floating-point register. The bits above `x` become zero. -/
def writeFloat (s : State) (r : Fin 32) (x : Nat) : State :=
  { s with vregs := fun i => if i = r then BitVec.ofNat 128 x else s.vregs i }

end A64

end -- public section
