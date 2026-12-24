-- Copyright 2026 Liam Harris
-- SPDX-License-Identifier: Apache-2.0
module

public import A64.Insn

public section

namespace A64

/-! Decoding: bits to `Instr`.

The field layouts were derived from the A64 encoding space and reconciled
against the anchor words of issue #7; every anchor is asserted in
`test/A64Test/Anchors.lean`, and the forms in scope also match what
llvm-mc assembles. Fixed fields are checked, so words outside this cut's
scope decode to `none` rather than to a wrong instruction. -/

/-- Build a `Fin bound` from a `Nat`, or `none` when out of range. -/
def mkFin (n bound : Nat) : Option (Fin bound) :=
  if h : n < bound then some ⟨n, h⟩ else none

/-- Bits `hi` down to `lo` of a 32-bit word's value, as a `Nat`. -/
def field (x : Nat) (hi lo : Nat) : Nat :=
  (x >>> lo) &&& ((1 <<< (hi - lo + 1)) - 1)

/-- The bit width of an element of a logical immediate: the position of the
highest set bit of `N:NOT(imms)`, a 7-bit number. Written as a chain of
comparisons so that `decide` can evaluate it. -/
def elemLog (comb : Nat) : Nat :=
  if comb ≥ 64 then 6 else if comb ≥ 32 then 5 else if comb ≥ 16 then 4
  else if comb ≥ 8 then 3 else if comb ≥ 4 then 2 else if comb ≥ 2 then 1 else 0

/-- The 64-bit mask a logical immediate names, or `none` for a reserved
encoding. An element of `2^len` bits holds `imms + 1` low ones (counted
within the element), rotated right by `immr`, and is repeated to fill 64
bits. Reserved: `N:NOT(imms)` below 2, or the run filling the whole element.
-/
def bitMask (n : Fin 2) (immr imms : Fin 64) : Option (BitVec 64) :=
  let comb := n.val * 64 + (63 - imms.val)
  let len := elemLog comb
  let levels := 2 ^ len - 1
  if len < 1 || imms.val &&& levels == levels then none else
  let s := imms.val &&& levels
  let r := immr.val &&& levels
  let e := 2 ^ len
  let welem := 2 ^ (s + 1) - 1
  let rot := ((welem >>> r) ||| (welem <<< (e - r))) % 2 ^ e
  some (BitVec.ofNat 64 ((List.range (64 / e)).foldl (fun acc i => acc ||| (rot <<< (i * e))) 0))

/-- The forms with `Rd`, `Rn` and `Rm` in which every other bit is fixed, by those bits. -/
def threeRegisters : List (Nat × (Fin 32 → Fin 32 → Fin 32 → Instr)) := [
  (0x9A000000, .adc),
  (0xBA000000, .adcs),
  (0xDA000000, .sbc),
  (0xFA000000, .sbcs),
  (0x9AC00800, .udiv),
  (0x9AC00C00, .sdiv),
  (0x9AC02000, .lslv),
  (0x9AC02400, .lsrv),
  (0x9AC02800, .asrv),
  (0x9AC02C00, .rorv),
  (0x1AC02C00, .rorvW),
  (0x9BC07C00, .umulh),
  (0x9B407C00, .smulh)]

/-- The forms with `Rd` and `Rn` in which every other bit is fixed, by those bits. -/
def twoRegisters : List (Nat × (Fin 32 → Fin 32 → Instr)) := [
  (0xDAC00000, .rbit),
  (0xDAC00C00, .rev),
  (0xDAC01000, .clz),
  (0x5AC00400, .rev16W),
  (0x5AC00800, .revW),
  (0x1E22C000, .fcvt true),
  (0x1E624000, .fcvt false),
  (0x9E670000, .fmovTo true),
  (0x1E270000, .fmovTo false),
  (0x9E660000, .fmovFrom true),
  (0x1E260000, .fmovFrom false),
  (0x0E205800, .cnt),
  (0x0E31B800, .addv),
  (0x0E013C00, .umov)]

/-- The floating-point forms with `Rd`, `Rn` and `Rm`, by their bits but for the precision in [22]. -/
def threeFloats : List (Nat × (Bool → Fin 32 → Fin 32 → Fin 32 → Instr)) := [
  (0x1E202800, .fadd),
  (0x1E203800, .fsub),
  (0x1E200800, .fmul),
  (0x1E201800, .fdiv),
  (0x1E204800, .fmax),
  (0x1E205800, .fmin),
  (0x1E206800, .fmaxnm),
  (0x1E207800, .fminnm)]

/-- The floating-point forms with `Rd` and `Rn`, by their bits but for the precision in [22]. -/
def twoFloats : List (Nat × (Bool → Fin 32 → Fin 32 → Instr)) := [
  (0x1E20C000, .fabs),
  (0x1E214000, .fneg),
  (0x1E21C000, .fsqrt),
  (0x1E244000, .frintn),
  (0x1E24C000, .frintp),
  (0x1E254000, .frintm),
  (0x1E25C000, .frintz),
  (0x1E264000, .frinta)]

/-- The conversions between floating point and integers, by their bits but for the width of the integer
in [31] and the precision in [22]. -/
def conversions : List (Nat × (Bool → Bool → Fin 32 → Fin 32 → Instr)) := [
  (0x1E380000, .fcvtzs),
  (0x1E390000, .fcvtzu),
  (0x1E220000, .scvtf),
  (0x1E230000, .ucvtf)]

/-- The atomic forms with `Rs`, `Rt` and `Rn`, by their bits but for the width in [31:30]. -/
def atomics : List (Nat × (Fin 4 → Fin 32 → Fin 32 → Fin 32 → Instr)) := [
  (0x38E00000, .ldaddal),
  (0x38E01000, .ldclral),
  (0x38E02000, .ldeoral),
  (0x38E03000, .ldsetal),
  (0x38E04000, .ldsmaxal),
  (0x38E05000, .ldsminal),
  (0x38E06000, .ldumaxal),
  (0x38E07000, .lduminal),
  (0x38E08000, .swpal),
  (0x08E0FC00, .casal)]

/-- The register number in the five bits from `lo`. -/
def register (x lo : Nat) : Fin 32 := Fin.ofNat 32 (field x (lo + 4) lo)

/-- Data processing with registers beyond the shifted and extended forms: the tables, bitfields,
multiplication with a third operand, and the conditional selects. -/
def decodeRegisters (x : Nat) : Option Instr :=
  let f := field x
  let rd := register x 0
  let rn := register x 5
  let rm := register x 16
  if let some make := threeRegisters.lookup (x &&& 0xFFE0FC00) then some (make rd rn rm)
  else if let some make := twoRegisters.lookup (x &&& 0xFFFFFC00) then some (make rd rn)
  -- UBFM and SBFM, 64-bit, where N [22] is 1.
  else if x &&& 0xFFC00000 == 0xD3400000 then
    some (.ubfm rd rn (Fin.ofNat 64 (f 21 16)) (Fin.ofNat 64 (f 15 10)))
  else if x &&& 0xFFC00000 == 0x93400000 then
    some (.sbfm rd rn (Fin.ofNat 64 (f 21 16)) (Fin.ofNat 64 (f 15 10)))
  else if x &&& 0xFFE08000 == 0x9B000000 then some (.madd rd rn rm (register x 10))
  else if x &&& 0xFFE08000 == 0x9B008000 then some (.msub rd rn rm (register x 10))
  else if x &&& 0xFFE00C00 == 0x9A800000 then some (.csel rd rn rm (Fin.ofNat 16 (f 15 12)))
  else if x &&& 0xFFE00C00 == 0x9A800400 then some (.csinc rd rn rm (Fin.ofNat 16 (f 15 12)))
  else none

/-- Floating point in single and double precision. -/
def decodeFloat (x : Nat) : Option Instr :=
  let wide := x.testBit 31
  let double := x.testBit 22
  let rd := register x 0
  let rn := register x 5
  let rm := register x 16
  if let some make := threeFloats.lookup (x &&& 0xFFA0FC00) then some (make double rd rn rm)
  else if let some make := twoFloats.lookup (x &&& 0xFFBFFC00) then some (make double rd rn)
  else if let some make := conversions.lookup (x &&& 0x7FBFFC00) then some (make wide double rd rn)
  else if x &&& 0xFFA08000 == 0x1F000000 then some (.fmadd double rd rn rm (register x 10))
  else if x &&& 0xFFA0FC1F == 0x1E202000 then some (.fcmp double rn rm)
  else none

/-- Loads and stores of one register with their width in [31:30]. The 64-bit forms with an unsigned
offset are `ldr` and `str` in `decode`. -/
def decodeSized (x : Nat) : Option Instr :=
  let f := field x
  let size : Fin 4 := Fin.ofNat 4 (f 31 30)
  let rt := register x 0
  let rn := register x 5
  if let some make := atomics.lookup (x &&& 0x3FE0FC00) then some (make size (register x 16) rt rn)
  else if x &&& 0x3FFFFC00 == 0x08DFFC00 then some (.ldar size rt rn)
  else if x &&& 0x3FFFFC00 == 0x089FFC00 then some (.stlr size rt rn)
  else if x &&& 0x3FE00C00 == 0x38400000 then some (.ldur size rt rn (f 20 12))
  else if x &&& 0x3FE00C00 == 0x38000000 then some (.stur size rt rn (f 20 12))
  else match mkFin (f 31 30) 3 with
    | none => none
    | some part =>
      if x &&& 0x3FC00000 == 0x39400000 then some (.ldrPart part rt rn (f 21 10))
      else if x &&& 0x3FC00000 == 0x39000000 then some (.strPart part rt rn (f 21 10))
      else none

/-- Branches to a register and the words without operands. -/
def decodeSystem (x : Nat) : Option Instr :=
  if x &&& 0xFFFFFC1F == 0xD61F0000 then some (.br (register x 5))
  else if x &&& 0xFFFFFC1F == 0xD63F0000 then some (.blr (register x 5))
  else if x == 0xD503201F then some .nop
  else if x == 0xD503203F then some .yield
  else if x == 0xD5033BBF then some .dmbIsh
  else none

/-- Decode one 32-bit instruction word. `none` means "not in this cut's
scope": a 32-bit variant, a shifted or extended register form beyond
LSL, an inverted logical form but ORN, or an encoding this model
does not cover. -/
def decode (w : BitVec 32) : Option Instr :=
  let x := w.toNat
  let f := field x
  let top6 := f 31 26
  -- Unconditional branch, immediate: 000101 is B, 100101 is BL.
  if top6 == 0b000101 then some (.b (f 25 0))
  else if top6 == 0b100101 then some (.bl (f 25 0))
  -- Data processing, immediate: ADD/ADDS/SUB/SUBS, 64-bit, no shift.
  -- op [30] picks ADD or SUB and S [29] picks the flag-setting form.
  else if f 31 31 == 1 && f 28 24 == 0b10001 && f 23 22 == 0 then
    match mkFin (f 4 0) 32, mkFin (f 9 5) 32 with
    | some rd, some rn =>
      let imm := f 21 10
      some (match f 30 30 == 1, f 29 29 == 1 with
        | false, false => .addImm rd rn imm
        | false, true => .addsImm rd rn imm
        | true, false => .subImm rd rn imm
        | true, true => .subsImm rd rn imm)
    | _, _ => none
  -- The same with the immediate shifted by 12 (sh [22] = 1); ADDS and SUBS are not in scope.
  else if f 31 31 == 1 && f 29 24 == 0b010001 && f 23 22 == 1 then
    let imm := f 21 10
    some (if f 30 30 == 0 then .addImmHigh (register x 0) (register x 5) imm
      else .subImmHigh (register x 0) (register x 5) imm)
  -- ADR: op [31] = 0 (1 is ADRP), immlo [30:29], immhi [23:5].
  else if f 31 31 == 0 && f 28 24 == 0b10000 then
    some (.adr (register x 0) (f 23 5 * 4 + f 30 29))
  -- Data processing, register: ADD/ADDS/SUB/SUBS, 64-bit, LSL only.
  -- Bit [21] = 0 tells the shifted form from the extended-register form.
  else if f 31 31 == 1 && f 28 24 == 0b01011 && f 23 22 == 0 && f 21 21 == 0 then
    match mkFin (f 4 0) 32, mkFin (f 9 5) 32, mkFin (f 20 16) 32 with
    | some rd, some rn, some rm =>
      let amt := f 15 10
      some (match f 30 30 == 1, f 29 29 == 1 with
        | false, false => .addReg rd rn rm amt
        | false, true => .addsReg rd rn rm amt
        | true, false => .subReg rd rn rm amt
        | true, true => .subsReg rd rn rm amt)
    | _, _, _ => none
  -- Data processing, extended register: ADD/ADDS/SUB/SUBS, 64-bit. opt
  -- [23:22] = 00 and bit [21] = 1; imm3 [12:10] above 4 is reserved.
  else if f 31 31 == 1 && f 28 24 == 0b01011 && f 23 22 == 0 && f 21 21 == 1
      && f 12 10 ≤ 4 then
    match mkFin (f 4 0) 32, mkFin (f 9 5) 32, mkFin (f 20 16) 32, mkFin (f 15 13) 8 with
    | some rd, some rn, some rm, some opt =>
      let amt := f 12 10
      some (match f 30 30 == 1, f 29 29 == 1 with
        | false, false => .addExt rd rn rm opt amt
        | false, true => .addsExt rd rn rm opt amt
        | true, false => .subExt rd rn rm opt amt
        | true, true => .subsExt rd rn rm opt amt)
    | _, _, _, _ => none
  -- Logical, shifted register: AND/ORR/EOR/ANDS, 64-bit, LSL only and
  -- N [21] = 0 (N = 1 is BIC/ORN/EON/BICS). opc [30:29] picks the form.
  else if f 31 31 == 1 && f 28 24 == 0b01010 && f 23 22 == 0 && f 21 21 == 0 then
    match mkFin (f 4 0) 32, mkFin (f 9 5) 32, mkFin (f 20 16) 32 with
    | some rd, some rn, some rm =>
      let amt := f 15 10
      some (match f 30 29 with
        | 0 => .andReg rd rn rm amt
        | 1 => .orrReg rd rn rm amt
        | 2 => .eorReg rd rn rm amt
        | _ => .andsReg rd rn rm amt)
    | _, _, _ => none
  -- ORN, shifted register, 64-bit, LSL only.
  else if f 31 21 == 0b10101010001 then
    some (.ornReg (register x 0) (register x 5) (register x 16) (f 15 10))
  -- Conditional branch: 01010100 in [31:24], o0 [4] = 0.
  else if f 31 24 == 0x54 && f 4 4 == 0 then
    match mkFin (f 3 0) 16 with
    | some cond => some (.bCond cond (f 23 5))
    | none => none
  -- Test and branch: 011011 in [30:25], op [24] picks TBNZ, and the bit
  -- number is b5 [31] then b40 [23:19].
  else if f 30 25 == 0b011011 then
    match mkFin (f 4 0) 32, mkFin (f 31 31 * 32 + f 23 19) 64 with
    | some rt, some bit =>
      some (if f 24 24 == 0 then .tbz rt bit (f 18 5) else .tbnz rt bit (f 18 5))
    | _, _ => none
  -- Compare and branch, 64-bit: 1011010 in [31:25], op [24] picks CBNZ.
  else if f 31 25 == 0b1011010 then
    match mkFin (f 4 0) 32 with
    | some rt => some (if f 24 24 == 0 then .cbz rt (f 23 5) else .cbnz rt (f 23 5))
    | none => none
  -- Logical, immediate: AND/ORR/EOR/ANDS, 64-bit. 100100 in [28:23], opc
  -- [30:29] picks the form; fields that name no mask do not decode.
  else if f 31 31 == 1 && f 28 23 == 0b100100 then
    match mkFin (f 4 0) 32, mkFin (f 9 5) 32, mkFin (f 22 22) 2, mkFin (f 21 16) 64,
        mkFin (f 15 10) 64 with
    | some rd, some rn, some n, some immr, some imms =>
      match bitMask n immr imms with
      | none => none
      | some _ => some (match f 30 29 with
        | 0 => .andImm rd rn n immr imms
        | 1 => .orrImm rd rn n immr imms
        | 2 => .eorImm rd rn n immr imms
        | _ => .andsImm rd rn n immr imms)
    | _, _, _, _, _ => none
  -- Load/store pair, 64-bit integer: opc = 10, 101, V = 0, then idx
  -- [24:23] (0 is the non-temporal LDNP/STNP, not in scope). The
  -- CONSTRAINED UNPREDICTABLE encodings do not decode: writeback with
  -- Rt or Rt2 equal to a general-purpose Rn, and LDP with Rt = Rt2.
  else if f 31 25 == 0b1010100 && f 24 23 != 0 then
    match mkFin (f 4 0) 32, mkFin (f 14 10) 32, mkFin (f 9 5) 32, mkFin (f 24 23) 4 with
    | some rt, some rt2, some rn, some idx =>
      let load := f 22 22 == 1
      let wback := idx.val != 2
      if wback && rn.val != 31 && (rt == rn || rt2 == rn) then none
      else if load && rt == rt2 then none
      else some (if load then .ldp rt rt2 rn idx (f 21 15) else .stp rt rt2 rn idx (f 21 15))
    | _, _, _, _ => none
  -- Wide immediate: MOVN (opc = 00), MOVZ (opc = 10), MOVK (opc = 11), 64-bit.
  else if f 31 31 == 1 && f 28 23 == 0b100101 then
    match mkFin (f 4 0) 32, mkFin (f 22 21) 4 with
    | some rd, some hw =>
      if f 30 29 == 0b00 then some (.movN rd (f 20 5) hw)
      else if f 30 29 == 0b10 then some (.movZ rd (f 20 5) hw)
      else if f 30 29 == 0b11 then some (.movK rd (f 20 5) hw)
      else none
    | _, _ => none
  -- Load and store, 64-bit, unsigned immediate offset: size = 11,
  -- fixed 111001, opc 01 is LDR and 00 is STR.
  else if top6 == 0b111110 && f 29 24 == 0b111001 then
    match mkFin (f 4 0) 32, mkFin (f 9 5) 32 with
    | some rt, some rn =>
      if f 23 22 == 0b01 then some (.ldr rt rn (f 21 10))
      else if f 23 22 == 0b00 then some (.str rt rn (f 21 10))
      else none
    | _, _ => none
  -- Return: 1101011001011111 in bits 31..16, zero fields elsewhere.
  else if f 31 16 == 0xD65F && f 15 10 == 0 && f 4 0 == 0 then
    match mkFin (f 9 5) 32 with
    | some rn => some (.ret rn)
    | none => none
  else decodeRegisters x <|> decodeFloat x <|> decodeSized x <|> decodeSystem x

end A64

end -- public section
