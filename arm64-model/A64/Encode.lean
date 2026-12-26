-- Copyright 2026 Liam Harris
-- SPDX-License-Identifier: Apache-2.0
module

public import A64.Insn

public section

namespace A64

/-! Encoding: `Instr` to bits.

Each base word carries its group's fixed bits, verified against the anchor
words of issue #7. Immediates and register numbers are masked into place,
so `encode` is total: out-of-range constructor values are masked rather
than rejected. It is meant for well-formed instructions, the ones `decode`
produces. -/

/-- A shifted-register form: base word, then Rm, the LSL amount, Rn and
Rd in their fields. -/
def regForm (base : Nat) (rd rn rm : Fin 32) (amt : Nat) : BitVec 32 :=
  BitVec.ofNat 32 (base ||| (rm.val <<< 16) ||| ((amt &&& 0x3F) <<< 10)
    ||| (rn.val <<< 5) ||| rd.val)

/-- An extended-register form: base word, then Rm, option, the shift
amount (0 to 4), Rn and Rd in their fields. -/
def extForm (base : Nat) (rd rn rm : Fin 32) (option : Fin 8) (amt : Nat) : BitVec 32 :=
  BitVec.ofNat 32 (base ||| (rm.val <<< 16) ||| (option.val <<< 13) ||| ((amt &&& 0x7) <<< 10)
    ||| (rn.val <<< 5) ||| rd.val)

/-- A logical-immediate form: base word, then N, immr, imms, Rn and Rd. -/
def logImmForm (base : Nat) (rd rn : Fin 32) (n : Fin 2) (immr imms : Fin 64) : BitVec 32 :=
  BitVec.ofNat 32 (base ||| (n.val <<< 22) ||| (immr.val <<< 16) ||| (imms.val <<< 10)
    ||| (rn.val <<< 5) ||| rd.val)

/-- A form of any width with a base register: base word, then the width, what `rest` holds, Rn and Rt. -/
def sizedForm (base size : Nat) (rt rn : Fin 32) (rest : Nat) : BitVec 32 :=
  BitVec.ofNat 32 (base ||| (size <<< 30) ||| rest ||| (rn.val <<< 5) ||| rt.val)

/-- A floating-point form: base word, then the two widths, Rm, Rn and Rd. -/
def floatForm (base : Nat) (wide double : Bool) (rd rn rm : Fin 32) : BitVec 32 :=
  regForm (base ||| (wide.toNat <<< 31) ||| (double.toNat <<< 22)) rd rn rm 0

/-- A load/store pair form, 64-bit: base word, then idx, L, imm7, Rt2, Rn
and Rt. -/
def pairForm (load : Bool) (rt rt2 rn : Fin 32) (idx : Fin 4) (imm7 : Nat) : BitVec 32 :=
  BitVec.ofNat 32 (0xA8000000 ||| (idx.val <<< 23) ||| ((if load then 1 else 0) <<< 22)
    ||| ((imm7 &&& 0x7F) <<< 15) ||| (rt2.val <<< 10) ||| (rn.val <<< 5) ||| rt.val)

/-- Encode one instruction. -/
def encode (i : Instr) : BitVec 32 :=
  match i with
  | .addImm rd rn imm =>
    BitVec.ofNat 32 (0x91000000 ||| ((imm &&& 0xFFF) <<< 10) ||| (rn.val <<< 5) ||| rd.val)
  | .subImm rd rn imm =>
    BitVec.ofNat 32 (0xD1000000 ||| ((imm &&& 0xFFF) <<< 10) ||| (rn.val <<< 5) ||| rd.val)
  | .addReg rd rn rm amt =>
    BitVec.ofNat 32 (0x8B000000 ||| (rm.val <<< 16) ||| ((amt &&& 0x3F) <<< 10)
      ||| (rn.val <<< 5) ||| rd.val)
  | .subReg rd rn rm amt =>
    BitVec.ofNat 32 (0xCB000000 ||| (rm.val <<< 16) ||| ((amt &&& 0x3F) <<< 10)
      ||| (rn.val <<< 5) ||| rd.val)
  | .movZ rd imm hw =>
    BitVec.ofNat 32 (0xD2800000 ||| ((imm &&& 0xFFFF) <<< 5) ||| (hw.val <<< 21) ||| rd.val)
  | .movK rd imm hw =>
    BitVec.ofNat 32 (0xF2800000 ||| ((imm &&& 0xFFFF) <<< 5) ||| (hw.val <<< 21) ||| rd.val)
  | .ldr rt rn imm =>
    BitVec.ofNat 32 (0xF9400000 ||| ((imm &&& 0xFFF) <<< 10) ||| (rn.val <<< 5) ||| rt.val)
  | .str rt rn imm =>
    BitVec.ofNat 32 (0xF9000000 ||| ((imm &&& 0xFFF) <<< 10) ||| (rn.val <<< 5) ||| rt.val)
  | .b imm => BitVec.ofNat 32 (0x14000000 ||| (imm &&& 0x3FFFFFF))
  | .bl imm => BitVec.ofNat 32 (0x94000000 ||| (imm &&& 0x3FFFFFF))
  | .ret rn => BitVec.ofNat 32 (0xD65F0000 ||| (rn.val <<< 5))
  | .addsImm rd rn imm =>
    BitVec.ofNat 32 (0xB1000000 ||| ((imm &&& 0xFFF) <<< 10) ||| (rn.val <<< 5) ||| rd.val)
  | .subsImm rd rn imm =>
    BitVec.ofNat 32 (0xF1000000 ||| ((imm &&& 0xFFF) <<< 10) ||| (rn.val <<< 5) ||| rd.val)
  | .addsReg rd rn rm amt => regForm 0xAB000000 rd rn rm amt
  | .subsReg rd rn rm amt => regForm 0xEB000000 rd rn rm amt
  | .andReg rd rn rm amt => regForm 0x8A000000 rd rn rm amt
  | .orrReg rd rn rm amt => regForm 0xAA000000 rd rn rm amt
  | .eorReg rd rn rm amt => regForm 0xCA000000 rd rn rm amt
  | .andsReg rd rn rm amt => regForm 0xEA000000 rd rn rm amt
  | .bCond cond imm => BitVec.ofNat 32 (0x54000000 ||| ((imm &&& 0x7FFFF) <<< 5) ||| cond.val)
  | .cbz rt imm => BitVec.ofNat 32 (0xB4000000 ||| ((imm &&& 0x7FFFF) <<< 5) ||| rt.val)
  | .cbnz rt imm => BitVec.ofNat 32 (0xB5000000 ||| ((imm &&& 0x7FFFF) <<< 5) ||| rt.val)
  | .addExt rd rn rm opt amt => extForm 0x8B200000 rd rn rm opt amt
  | .subExt rd rn rm opt amt => extForm 0xCB200000 rd rn rm opt amt
  | .addsExt rd rn rm opt amt => extForm 0xAB200000 rd rn rm opt amt
  | .subsExt rd rn rm opt amt => extForm 0xEB200000 rd rn rm opt amt
  | .tbz rt bit imm => BitVec.ofNat 32 (0x36000000 ||| ((bit.val >>> 5) <<< 31)
      ||| ((bit.val &&& 0x1F) <<< 19) ||| ((imm &&& 0x3FFF) <<< 5) ||| rt.val)
  | .tbnz rt bit imm => BitVec.ofNat 32 (0x37000000 ||| ((bit.val >>> 5) <<< 31)
      ||| ((bit.val &&& 0x1F) <<< 19) ||| ((imm &&& 0x3FFF) <<< 5) ||| rt.val)
  | .andImm rd rn n immr imms => logImmForm 0x92000000 rd rn n immr imms
  | .orrImm rd rn n immr imms => logImmForm 0xB2000000 rd rn n immr imms
  | .eorImm rd rn n immr imms => logImmForm 0xD2000000 rd rn n immr imms
  | .andsImm rd rn n immr imms => logImmForm 0xF2000000 rd rn n immr imms
  | .stp rt rt2 rn idx imm => pairForm false rt rt2 rn idx imm
  | .ldp rt rt2 rn idx imm => pairForm true rt rt2 rn idx imm
  | .movN rd imm hw =>
    BitVec.ofNat 32 (0x92800000 ||| (hw.val <<< 21) ||| ((imm &&& 0xFFFF) <<< 5) ||| rd.val)
  | .addImmHigh rd rn imm =>
    BitVec.ofNat 32 (0x91400000 ||| ((imm &&& 0xFFF) <<< 10) ||| (rn.val <<< 5) ||| rd.val)
  | .subImmHigh rd rn imm =>
    BitVec.ofNat 32 (0xD1400000 ||| ((imm &&& 0xFFF) <<< 10) ||| (rn.val <<< 5) ||| rd.val)
  | .adr rd imm => BitVec.ofNat 32 (0x10000000 ||| ((imm &&& 3) <<< 29)
      ||| (((imm >>> 2) &&& 0x7FFFF) <<< 5) ||| rd.val)
  | .ornReg rd rn rm amt => regForm 0xAA200000 rd rn rm amt
  | .adc rd rn rm => regForm 0x9A000000 rd rn rm 0
  | .adcs rd rn rm => regForm 0xBA000000 rd rn rm 0
  | .sbc rd rn rm => regForm 0xDA000000 rd rn rm 0
  | .sbcs rd rn rm => regForm 0xFA000000 rd rn rm 0
  | .udiv rd rn rm => regForm 0x9AC00800 rd rn rm 0
  | .sdiv rd rn rm => regForm 0x9AC00C00 rd rn rm 0
  | .lslv rd rn rm => regForm 0x9AC02000 rd rn rm 0
  | .lsrv rd rn rm => regForm 0x9AC02400 rd rn rm 0
  | .asrv rd rn rm => regForm 0x9AC02800 rd rn rm 0
  | .rorv rd rn rm => regForm 0x9AC02C00 rd rn rm 0
  | .rorvW rd rn rm => regForm 0x1AC02C00 rd rn rm 0
  | .umulh rd rn rm => regForm 0x9BC07C00 rd rn rm 0
  | .smulh rd rn rm => regForm 0x9B407C00 rd rn rm 0
  | .rbit rd rn => regForm 0xDAC00000 rd rn 0 0
  | .rev rd rn => regForm 0xDAC00C00 rd rn 0 0
  | .clz rd rn => regForm 0xDAC01000 rd rn 0 0
  | .rev16W rd rn => regForm 0x5AC00400 rd rn 0 0
  | .revW rd rn => regForm 0x5AC00800 rd rn 0 0
  | .ubfm rd rn immr imms => logImmForm 0xD3400000 rd rn 1 immr imms
  | .sbfm rd rn immr imms => logImmForm 0x93400000 rd rn 1 immr imms
  | .madd rd rn rm ra => regForm 0x9B000000 rd rn rm ra.val
  | .msub rd rn rm ra => regForm 0x9B008000 rd rn rm ra.val
  | .csel rd rn rm cond => regForm 0x9A800000 rd rn rm (cond.val <<< 2)
  | .csinc rd rn rm cond => regForm 0x9A800400 rd rn rm (cond.val <<< 2)
  | .ldrPart size rt rn imm => sizedForm 0x39400000 size.val rt rn ((imm &&& 0xFFF) <<< 10)
  | .strPart size rt rn imm => sizedForm 0x39000000 size.val rt rn ((imm &&& 0xFFF) <<< 10)
  | .ldur size rt rn imm => sizedForm 0x38400000 size.val rt rn ((imm &&& 0x1FF) <<< 12)
  | .stur size rt rn imm => sizedForm 0x38000000 size.val rt rn ((imm &&& 0x1FF) <<< 12)
  | .ldar size rt rn => sizedForm 0x08DFFC00 size.val rt rn 0
  | .stlr size rt rn => sizedForm 0x089FFC00 size.val rt rn 0
  | .ldaddal size rs rt rn => sizedForm 0x38E00000 size.val rt rn (rs.val <<< 16)
  | .ldclral size rs rt rn => sizedForm 0x38E01000 size.val rt rn (rs.val <<< 16)
  | .ldeoral size rs rt rn => sizedForm 0x38E02000 size.val rt rn (rs.val <<< 16)
  | .ldsetal size rs rt rn => sizedForm 0x38E03000 size.val rt rn (rs.val <<< 16)
  | .ldsmaxal size rs rt rn => sizedForm 0x38E04000 size.val rt rn (rs.val <<< 16)
  | .ldsminal size rs rt rn => sizedForm 0x38E05000 size.val rt rn (rs.val <<< 16)
  | .ldumaxal size rs rt rn => sizedForm 0x38E06000 size.val rt rn (rs.val <<< 16)
  | .lduminal size rs rt rn => sizedForm 0x38E07000 size.val rt rn (rs.val <<< 16)
  | .swpal size rs rt rn => sizedForm 0x38E08000 size.val rt rn (rs.val <<< 16)
  | .casal size rs rt rn => sizedForm 0x08E0FC00 size.val rt rn (rs.val <<< 16)
  | .br rn => BitVec.ofNat 32 (0xD61F0000 ||| (rn.val <<< 5))
  | .blr rn => BitVec.ofNat 32 (0xD63F0000 ||| (rn.val <<< 5))
  | .nop => 0xD503201F
  | .yield => 0xD503203F
  | .dmbIsh => 0xD5033BBF
  | .fadd double rd rn rm => floatForm 0x1E202800 false double rd rn rm
  | .fsub double rd rn rm => floatForm 0x1E203800 false double rd rn rm
  | .fmul double rd rn rm => floatForm 0x1E200800 false double rd rn rm
  | .fdiv double rd rn rm => floatForm 0x1E201800 false double rd rn rm
  | .fmax double rd rn rm => floatForm 0x1E204800 false double rd rn rm
  | .fmin double rd rn rm => floatForm 0x1E205800 false double rd rn rm
  | .fmaxnm double rd rn rm => floatForm 0x1E206800 false double rd rn rm
  | .fminnm double rd rn rm => floatForm 0x1E207800 false double rd rn rm
  | .fmadd double rd rn rm ra => floatForm (0x1F000000 ||| (ra.val <<< 10)) false double rd rn rm
  | .fabs double rd rn => floatForm 0x1E20C000 false double rd rn 0
  | .fneg double rd rn => floatForm 0x1E214000 false double rd rn 0
  | .fsqrt double rd rn => floatForm 0x1E21C000 false double rd rn 0
  | .frintn double rd rn => floatForm 0x1E244000 false double rd rn 0
  | .frintp double rd rn => floatForm 0x1E24C000 false double rd rn 0
  | .frintm double rd rn => floatForm 0x1E254000 false double rd rn 0
  | .frintz double rd rn => floatForm 0x1E25C000 false double rd rn 0
  | .frinta double rd rn => floatForm 0x1E264000 false double rd rn 0
  | .fcmp double rn rm => floatForm 0x1E202000 false double 0 rn rm
  | .fcvt true rd rn => regForm 0x1E22C000 rd rn 0 0
  | .fcvt false rd rn => regForm 0x1E624000 rd rn 0 0
  | .fmovTo double rd rn => floatForm 0x1E270000 double double rd rn 0
  | .fmovFrom double rd rn => floatForm 0x1E260000 double double rd rn 0
  | .fcvtzs wide double rd rn => floatForm 0x1E380000 wide double rd rn 0
  | .fcvtzu wide double rd rn => floatForm 0x1E390000 wide double rd rn 0
  | .scvtf wide double rd rn => floatForm 0x1E220000 wide double rd rn 0
  | .ucvtf wide double rd rn => floatForm 0x1E230000 wide double rd rn 0
  | .cnt rd rn => regForm 0x0E205800 rd rn 0 0
  | .addv rd rn => regForm 0x0E31B800 rd rn 0 0
  | .umov rd rn => regForm 0x0E013C00 rd rn 0 0

end A64

end -- public section
