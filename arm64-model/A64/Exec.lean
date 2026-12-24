-- Copyright 2026 Liam Harris
-- SPDX-License-Identifier: Apache-2.0
module

public import A64.Decode
public import A64.Float
public import A64.Insn
public import A64.State

public section

namespace A64

/-! Execution: one instruction applied to the state.

Choices of this cut, all deliberate: a load from an unmapped address reads
as zero, and a store always writes its map, because no faults are modelled
yet; what other threads see is not modelled either, so an atomic form is a
load and a store; `step` yields `none` when the fetch misses or the word
does not decode. RET, BR, BLR and the addresses of loads and stores follow the Linux user-mode
tag rule (`registerTarget`). Register 31 is XZR or SP by field (see
`State`): SP is the base of
every load and store, `rd` of AND, ORR and EOR immediate, `rd` and `rn` of ADD and
SUB immediate and extended register,
and `rn` of ADDS and SUBS immediate and extended register, whose
destination 31 is XZR. Misaligned SP is not
checked: real hardware faults on a load or store through an SP that is not
16-byte aligned, and this model has no faults yet. The flag-setting forms
write all of NZCV; `B.cond`, the conditional selects and the forms with carry read it. -/

/-- An immediate of `bits` bits as a signed number. -/
def signedImm (bits imm : Nat) : Word :=
  if imm < 1 <<< (bits - 1) then BitVec.ofNat 64 imm else -BitVec.ofNat 64 ((1 <<< bits) - imm)

/-- Branch target of the PC-relative forms: PC plus a signed immediate of `bits` bits, in units of 4
bytes. -/
def branchTarget (bits : Nat) (pc : Word) (imm : Nat) : Word :=
  pc + signedImm bits imm * BitVec.ofNat 64 4

/-- The Linux user-mode rule for an address held in a register, whether a
branch target or the effective address of a load or store: the top byte of a
user address is a tag the processor drops, so with bit 55 clear bits 63 to
56 become zero. With bit 55 set the address is not a user address and stays
as it is; nothing is mapped there, so on hardware the access faults. -/
def registerTarget (target : Word) : Word :=
  if target.getLsbD 55 then target else target &&& 0x00FFFFFFFFFFFFFF

/-- NZCV of `a + b + cin`, the flags of ADDS (`cin = 0`) and of SUBS, which
adds the complement of its second operand with `cin = 1`. C is the
unsigned carry out; V is set when both operands have one sign and the
result the other. -/
def addFlags (a b : Word) (cin : Nat) : Flags :=
  let r := a + b + BitVec.ofNat 64 cin
  { n := r.msb, z := r == 0, c := a.toNat + b.toNat + cin ≥ 2 ^ 64,
    v := a.msb == b.msb && r.msb != a.msb }

/-- Whether a condition code holds of NZCV. Bits [3:1] pick the test and
bit [0] inverts it, except for 1111 (NV), which holds like 1110 (AL). -/
def condHolds (f : Flags) (cond : Fin 16) : Bool :=
  let base := match cond.val >>> 1 with
    | 0 => f.z                        -- EQ / NE
    | 1 => f.c                        -- CS / CC
    | 2 => f.n                        -- MI / PL
    | 3 => f.v                        -- VS / VC
    | 4 => f.c && !f.z                -- HI / LS
    | 5 => f.n == f.v                 -- GE / LT
    | 6 => !f.z && f.n == f.v         -- GT / LE
    | _ => true                       -- AL / NV
  if cond.val % 2 == 1 && cond.val != 15 then !base else base

/-- The byte offset of a pair form: a sign-extended imm7 times 8. -/
def pairOffset (imm7 : Nat) : Word :=
  signedImm 7 imm7 * BitVec.ofNat 64 8

/-- The second operand of an extended-register form: `w` cut to a byte,
halfword, word or doubleword and zero- (`option` 0 to 3) or sign-extended
(4 to 7) back to 64 bits, then shifted left by `amt`. -/
def extendReg (w : Word) (option : Fin 8) (amt : Nat) : Word :=
  let e : Word := match option.val with
    | 0 => (w.setWidth 8).setWidth 64
    | 1 => (w.setWidth 16).setWidth 64
    | 2 => (w.setWidth 32).setWidth 64
    | 4 => (w.setWidth 8).signExtend 64
    | 5 => (w.setWidth 16).signExtend 64
    | 6 => (w.setWidth 32).signExtend 64
    | _ => w
  e <<< amt

/-- What `UBFM` (or with `signed` `SBFM`) makes of `w`. From `immr` up to `imms` the bits go to the
bottom; when `imms` is below `immr` the low `imms + 1` bits go up by `64 - immr`. Below them are zeros,
and above them zeros or copies of the highest. -/
def bitfield (signed : Bool) (w : Word) (immr imms : Nat) : Word :=
  let down := immr ≤ imms
  let width := if down then imms - immr + 1 else imms + 1
  let top := (if down then w >>> immr else w) <<< (64 - width)
  let low := if signed then top.sshiftRight (64 - width) else top >>> (64 - width)
  if down then low else low <<< (64 - immr)

/-- The number of zero bits above the highest one. -/
def leadingZeros (w : Word) : Nat :=
  (List.range 64).foldl (fun n i => if w.getLsbD i then 63 - i else n) 64

/-- The bits in the other order. -/
def reverseBits (w : Word) : Word :=
  BitVec.ofNat 64 ((List.range 64).foldl (fun n i => 2 * n + (w.getLsbD i).toNat) 0)

/-- The low `count` bytes in the other order, below zeros. -/
def reverseBytes (count : Nat) (w : Word) : Word :=
  BitVec.ofNat 64 ((List.range count).foldl (fun n i => 256 * n + (w >>> (8 * i)).toNat % 256) 0)

/-- C as a number. -/
def carry (s : State) : Nat := s.flags.c.toNat

/-- The low `2^size` bytes of `w`, below zeros. -/
def cut (size : Fin 4) (w : Word) : Word := bitfield false w 0 (8 <<< size.val - 1)

/-- The low `2^size` bytes of `w` as a signed number. -/
def signedCut (size : Fin 4) (w : Word) : Int := (bitfield true w 0 (8 <<< size.val - 1)).toInt

/-- The byte at an address, out of the aligned word that holds it: `mem` is keyed by aligned addresses,
and the lowest byte of a word comes first. Where nothing is mapped it is zero. -/
def byteAt (s : State) (a : Nat) : Nat :=
  ((s.mem (a - a % 8)).getD 0 >>> (8 * (a % 8))).toNat % 256

/-- The `2^size` bytes at an address, below zeros. -/
def load (s : State) (size : Fin 4) (addr : Word) : Word :=
  BitVec.ofNat 64 ((List.range (1 <<< size.val)).foldr (fun i n => 256 * n + byteAt s (addr.toNat + i)) 0)

/-- Write the low `2^size` bytes of `w` at an address. -/
def store (s : State) (size : Fin 4) (addr w : Word) : State :=
  let first := addr.toNat
  let stop := first + (1 <<< size.val)
  let mem := fun a =>
    if a % 8 == 0 && a < stop && first < a + 8 then
      some (BitVec.ofNat 64 ((List.range 8).foldr (fun i n =>
        256 * n + (if first ≤ a + i && a + i < stop then (w >>> (8 * (a + i - first))).toNat % 256
          else byteAt s (a + i))) 0))
    else s.mem a
  { s with mem := mem }

/-- The address of a load or store: the base register and an offset, without the tag. -/
def dataAddress (s : State) (rn : Fin 32) (offset : Word) : Word :=
  registerTarget (readRegSP s rn + offset)

/-- PC after a non-branch instruction: the next word. -/
def nextPc (s : State) : State := { s with pc := s.pc + BitVec.ofNat 64 4 }

/-- An atomic form: `f old operand` goes to memory, where both are cut to the width, and the old value to
`rt`. -/
def atomic (s : State) (size : Fin 4) (rs rt rn : Fin 32) (f : Word → Word → Word) : State :=
  let addr := dataAddress s rn 0
  let old := load s size addr
  writeReg (store (nextPc s) size addr (f old (cut size (readReg s rs)))) rt old

/-- The bits of an `X` or `D` register, or else of a `W` or `S` register. -/
def widthOf (large : Bool) : Nat := if large then 64 else 32

/-- A floating-point form with one operand. -/
def float1 (s : State) (double : Bool) (rd rn : Fin 32) (f : Format → Nat → Nat) : State :=
  writeFloat (nextPc s) rd (f (format double) (readFloat s (widthOf double) rn))

/-- A floating-point form with two operands. -/
def float2 (s : State) (double : Bool) (rd rn rm : Fin 32) (f : Format → Nat → Nat → Nat) : State :=
  float1 s double rd rn fun t x => f t x (readFloat s (widthOf double) rm)

/-- NZCV of a comparison, where an operand that is a NaN has no order. -/
def compareFlags (t : Format) (x y : Nat) : Flags :=
  if t.isNan x || t.isNan y then { c := true, v := true }
  else { n := t.rank x < t.rank y, z := t.rank x == t.rank y, c := t.rank y ≤ t.rank x }

/-- From floating point to an integer register. -/
def toRegister (s : State) (isSigned wide double : Bool) (rd rn : Fin 32) : State :=
  let bits := widthOf wide
  let value := (format double).toInteger isSigned bits (readFloat s (widthOf double) rn)
  writeReg (nextPc s) rd ((BitVec.ofInt bits value).setWidth 64)

/-- The number of ones. -/
def ones (n : Nat) : Nat := (List.range 8).foldl (fun sum i => sum + (n.testBit i).toNat) 0

/-- Run one instruction. Every instruction moves PC on, except the branch
forms, which set it to their target when taken. -/
def exec (s : State) (i : Instr) : State :=
  match i with
  | .b imm => { s with pc := branchTarget 26 s.pc imm }
  | .bl imm => writeReg { s with pc := branchTarget 26 s.pc imm } 30 (s.pc + 4)
  | .ret rn => { s with pc := registerTarget (readReg s rn) }
  | .addImm rd rn imm => writeRegSP (nextPc s) rd (readRegSP s rn + BitVec.ofNat 64 imm)
  | .subImm rd rn imm => writeRegSP (nextPc s) rd (readRegSP s rn - BitVec.ofNat 64 imm)
  | .addReg rd rn rm amt =>
    writeReg (nextPc s) rd (readReg s rn + (readReg s rm <<< amt))
  | .subReg rd rn rm amt =>
    writeReg (nextPc s) rd (readReg s rn - (readReg s rm <<< amt))
  | .movZ rd imm hw =>
    writeReg (nextPc s) rd (BitVec.ofNat 64 (imm &&& 0xFFFF) <<< (hw.val * 16))
  | .movK rd imm hw =>
    let sh := hw.val * 16
    let ins := BitVec.ofNat 64 (imm &&& 0xFFFF) <<< sh
    let msk := (BitVec.ofNat 64 0xFFFF) <<< sh
    writeReg (nextPc s) rd ((readReg s rd &&& ~~~msk) ||| ins)
  | .ldr rt rn imm =>
    writeReg (nextPc s) rt (load s 3 (dataAddress s rn (BitVec.ofNat 64 (imm * 8))))
  | .addsImm rd rn imm =>
    let a := readRegSP s rn
    let b := BitVec.ofNat 64 imm
    writeReg { nextPc s with flags := addFlags a b 0 } rd (a + b)
  | .subsImm rd rn imm =>
    let a := readRegSP s rn
    let b := BitVec.ofNat 64 imm
    writeReg { nextPc s with flags := addFlags a (~~~b) 1 } rd (a - b)
  | .addsReg rd rn rm amt =>
    let a := readReg s rn
    let b := readReg s rm <<< amt
    writeReg { nextPc s with flags := addFlags a b 0 } rd (a + b)
  | .subsReg rd rn rm amt =>
    let a := readReg s rn
    let b := readReg s rm <<< amt
    writeReg { nextPc s with flags := addFlags a (~~~b) 1 } rd (a - b)
  | .andReg rd rn rm amt => writeReg (nextPc s) rd (readReg s rn &&& (readReg s rm <<< amt))
  | .orrReg rd rn rm amt => writeReg (nextPc s) rd (readReg s rn ||| (readReg s rm <<< amt))
  | .eorReg rd rn rm amt => writeReg (nextPc s) rd (readReg s rn ^^^ (readReg s rm <<< amt))
  | .andsReg rd rn rm amt =>
    let r := readReg s rn &&& (readReg s rm <<< amt)
    writeReg { nextPc s with flags := { n := r.msb, z := r == 0, c := false, v := false } } rd r
  | .bCond cond imm =>
    if condHolds s.flags cond then { s with pc := branchTarget 19 s.pc imm } else nextPc s
  | .cbz rt imm =>
    if readReg s rt == 0 then { s with pc := branchTarget 19 s.pc imm } else nextPc s
  | .cbnz rt imm =>
    if readReg s rt != 0 then { s with pc := branchTarget 19 s.pc imm } else nextPc s
  | .addExt rd rn rm opt amt =>
    writeRegSP (nextPc s) rd (readRegSP s rn + extendReg (readReg s rm) opt amt)
  | .subExt rd rn rm opt amt =>
    writeRegSP (nextPc s) rd (readRegSP s rn - extendReg (readReg s rm) opt amt)
  | .addsExt rd rn rm opt amt =>
    let a := readRegSP s rn
    let b := extendReg (readReg s rm) opt amt
    writeReg { nextPc s with flags := addFlags a b 0 } rd (a + b)
  | .subsExt rd rn rm opt amt =>
    let a := readRegSP s rn
    let b := extendReg (readReg s rm) opt amt
    writeReg { nextPc s with flags := addFlags a (~~~b) 1 } rd (a - b)
  | .tbz rt bit imm =>
    if !(readReg s rt).getLsbD bit.val then { s with pc := branchTarget 14 s.pc imm } else nextPc s
  | .tbnz rt bit imm =>
    if (readReg s rt).getLsbD bit.val then { s with pc := branchTarget 14 s.pc imm } else nextPc s
  | .andImm rd rn n immr imms =>
    writeRegSP (nextPc s) rd (readReg s rn &&& (bitMask n immr imms).getD 0)
  | .orrImm rd rn n immr imms =>
    writeRegSP (nextPc s) rd (readReg s rn ||| (bitMask n immr imms).getD 0)
  | .eorImm rd rn n immr imms =>
    writeRegSP (nextPc s) rd (readReg s rn ^^^ (bitMask n immr imms).getD 0)
  | .andsImm rd rn n immr imms =>
    let r := readReg s rn &&& (bitMask n immr imms).getD 0
    writeReg { nextPc s with flags := { n := r.msb, z := r == 0, c := false, v := false } } rd r
  | .stp rt rt2 rn idx imm =>
    let offset := pairOffset imm
    let addr := dataAddress s rn (if idx.val == 1 then 0 else offset)
    let s' := store (store (nextPc s) 3 addr (readReg s rt)) 3 (addr + 8) (readReg s rt2)
    if idx.val == 2 then s' else writeRegSP s' rn (readRegSP s rn + offset)
  | .ldp rt rt2 rn idx imm =>
    let offset := pairOffset imm
    let addr := dataAddress s rn (if idx.val == 1 then 0 else offset)
    let s' := writeReg (writeReg (nextPc s) rt (load s 3 addr)) rt2 (load s 3 (addr + 8))
    if idx.val == 2 then s' else writeRegSP s' rn (readRegSP s rn + offset)
  | .str rt rn imm =>
    store (nextPc s) 3 (dataAddress s rn (BitVec.ofNat 64 (imm * 8))) (readReg s rt)
  | .movN rd imm hw =>
    writeReg (nextPc s) rd (~~~(BitVec.ofNat 64 (imm &&& 0xFFFF) <<< (hw.val * 16)))
  | .addImmHigh rd rn imm =>
    writeRegSP (nextPc s) rd (readRegSP s rn + BitVec.ofNat 64 (imm <<< 12))
  | .subImmHigh rd rn imm =>
    writeRegSP (nextPc s) rd (readRegSP s rn - BitVec.ofNat 64 (imm <<< 12))
  | .adr rd imm => writeReg (nextPc s) rd (s.pc + signedImm 21 imm)
  | .adc rd rn rm =>
    writeReg (nextPc s) rd (readReg s rn + readReg s rm + BitVec.ofNat 64 (carry s))
  | .adcs rd rn rm =>
    let a := readReg s rn
    let b := readReg s rm
    writeReg { nextPc s with flags := addFlags a b (carry s) } rd (a + b + BitVec.ofNat 64 (carry s))
  | .sbc rd rn rm =>
    writeReg (nextPc s) rd (readReg s rn + ~~~(readReg s rm) + BitVec.ofNat 64 (carry s))
  | .sbcs rd rn rm =>
    let a := readReg s rn
    let b := ~~~(readReg s rm)
    writeReg { nextPc s with flags := addFlags a b (carry s) } rd (a + b + BitVec.ofNat 64 (carry s))
  | .ornReg rd rn rm amt => writeReg (nextPc s) rd (readReg s rn ||| ~~~(readReg s rm <<< amt))
  | .lslv rd rn rm => writeReg (nextPc s) rd (readReg s rn <<< ((readReg s rm).toNat % 64))
  | .lsrv rd rn rm => writeReg (nextPc s) rd (readReg s rn >>> ((readReg s rm).toNat % 64))
  | .asrv rd rn rm =>
    writeReg (nextPc s) rd ((readReg s rn).sshiftRight ((readReg s rm).toNat % 64))
  | .rorv rd rn rm =>
    writeReg (nextPc s) rd ((readReg s rn).rotateRight ((readReg s rm).toNat % 64))
  | .rorvW rd rn rm =>
    let w := (readReg s rn).setWidth 32
    writeReg (nextPc s) rd ((w.rotateRight ((readReg s rm).toNat % 32)).setWidth 64)
  | .ubfm rd rn immr imms => writeReg (nextPc s) rd (bitfield false (readReg s rn) immr imms)
  | .sbfm rd rn immr imms => writeReg (nextPc s) rd (bitfield true (readReg s rn) immr imms)
  | .madd rd rn rm ra => writeReg (nextPc s) rd (readReg s ra + readReg s rn * readReg s rm)
  | .msub rd rn rm ra => writeReg (nextPc s) rd (readReg s ra - readReg s rn * readReg s rm)
  | .umulh rd rn rm =>
    writeReg (nextPc s) rd (BitVec.ofNat 64 ((readReg s rn).toNat * (readReg s rm).toNat / 2 ^ 64))
  | .smulh rd rn rm =>
    writeReg (nextPc s) rd (BitVec.ofInt 64 ((readReg s rn).toInt * (readReg s rm).toInt / 2 ^ 64))
  | .udiv rd rn rm => writeReg (nextPc s) rd (readReg s rn / readReg s rm)
  | .sdiv rd rn rm => writeReg (nextPc s) rd ((readReg s rn).sdiv (readReg s rm))
  | .clz rd rn => writeReg (nextPc s) rd (BitVec.ofNat 64 (leadingZeros (readReg s rn)))
  | .rbit rd rn => writeReg (nextPc s) rd (reverseBits (readReg s rn))
  | .rev rd rn => writeReg (nextPc s) rd (reverseBytes 8 (readReg s rn))
  | .revW rd rn => writeReg (nextPc s) rd (reverseBytes 4 (readReg s rn))
  | .rev16W rd rn =>
    let w := readReg s rn
    writeReg (nextPc s) rd (reverseBytes 2 (w >>> 16) <<< 16 ||| reverseBytes 2 w)
  | .csel rd rn rm cond =>
    writeReg (nextPc s) rd (if condHolds s.flags cond then readReg s rn else readReg s rm)
  | .csinc rd rn rm cond =>
    writeReg (nextPc s) rd (if condHolds s.flags cond then readReg s rn else readReg s rm + 1)
  | .ldrPart size rt rn imm =>
    let size := size.castSucc
    writeReg (nextPc s) rt (load s size (dataAddress s rn (BitVec.ofNat 64 (imm <<< size.val))))
  | .strPart size rt rn imm =>
    let size := size.castSucc
    store (nextPc s) size (dataAddress s rn (BitVec.ofNat 64 (imm <<< size.val))) (readReg s rt)
  | .ldur size rt rn imm =>
    writeReg (nextPc s) rt (load s size (dataAddress s rn (signedImm 9 imm)))
  | .stur size rt rn imm =>
    store (nextPc s) size (dataAddress s rn (signedImm 9 imm)) (readReg s rt)
  | .ldar size rt rn => writeReg (nextPc s) rt (load s size (dataAddress s rn 0))
  | .stlr size rt rn => store (nextPc s) size (dataAddress s rn 0) (readReg s rt)
  | .swpal size rs rt rn => atomic s size rs rt rn (fun _ w => w)
  | .ldaddal size rs rt rn => atomic s size rs rt rn (· + ·)
  | .ldclral size rs rt rn => atomic s size rs rt rn (fun old w => old &&& ~~~w)
  | .ldeoral size rs rt rn => atomic s size rs rt rn (· ^^^ ·)
  | .ldsetal size rs rt rn => atomic s size rs rt rn (· ||| ·)
  | .ldsmaxal size rs rt rn => atomic s size rs rt rn fun old w =>
    if signedCut size old < signedCut size w then w else old
  | .ldsminal size rs rt rn => atomic s size rs rt rn fun old w =>
    if signedCut size w < signedCut size old then w else old
  | .ldumaxal size rs rt rn => atomic s size rs rt rn fun old w =>
    if old.toNat < w.toNat then w else old
  | .lduminal size rs rt rn => atomic s size rs rt rn fun old w =>
    if w.toNat < old.toNat then w else old
  | .casal size rs rt rn => atomic s size rt rs rn fun old w =>
    if old == cut size (readReg s rs) then w else old
  | .br rn => { s with pc := registerTarget (readReg s rn) }
  | .blr rn => writeReg { s with pc := registerTarget (readReg s rn) } 30 (s.pc + 4)
  | .nop | .yield | .dmbIsh => nextPc s
  | .fadd double rd rn rm => float2 s double rd rn rm Format.add
  | .fsub double rd rn rm => float2 s double rd rn rm Format.sub
  | .fmul double rd rn rm => float2 s double rd rn rm Format.mul
  | .fdiv double rd rn rm => float2 s double rd rn rm Format.div
  | .fmax double rd rn rm => float2 s double rd rn rm Format.max
  | .fmin double rd rn rm => float2 s double rd rn rm Format.min
  | .fmaxnm double rd rn rm => float2 s double rd rn rm fun t => t.preferNumber t.max
  | .fminnm double rd rn rm => float2 s double rd rn rm fun t => t.preferNumber t.min
  | .fmadd double rd rn rm ra =>
    float2 s double rd rn rm fun t => t.mulAdd (readFloat s (widthOf double) ra)
  | .fabs double rd rn => float1 s double rd rn Format.magnitude
  | .fneg double rd rn => float1 s double rd rn Format.negate
  | .fsqrt double rd rn => float1 s double rd rn Format.sqrt
  | .frintn double rd rn => float1 s double rd rn (·.roundToWhole .nearest)
  | .frintp double rd rn => float1 s double rd rn (·.roundToWhole .up)
  | .frintm double rd rn => float1 s double rd rn (·.roundToWhole .down)
  | .frintz double rd rn => float1 s double rd rn (·.roundToWhole .zero)
  | .frinta double rd rn => float1 s double rd rn (·.roundToWhole .away)
  | .fcmp double rn rm =>
    let read := readFloat s (widthOf double)
    { nextPc s with flags := compareFlags (format double) (read rn) (read rm) }
  | .fcvt double rd rn => float1 s (!double) rd rn (·.convert (format double))
  | .fmovTo double rd rn => writeFloat (nextPc s) rd ((readReg s rn).toNat % (1 <<< widthOf double))
  | .fmovFrom double rd rn => writeReg (nextPc s) rd (BitVec.ofNat 64 (readFloat s (widthOf double) rn))
  | .fcvtzs wide double rd rn => toRegister s true wide double rd rn
  | .fcvtzu wide double rd rn => toRegister s false wide double rd rn
  | .scvtf wide double rd rn =>
    writeFloat (nextPc s) rd ((format double).ofInteger ((readReg s rn).setWidth (widthOf wide)).toInt)
  | .ucvtf wide double rd rn =>
    writeFloat (nextPc s) rd ((format double).ofInteger ((readReg s rn).setWidth (widthOf wide)).toNat)
  | .cnt rd rn =>
    writeFloat (nextPc s) rd ((List.range 8).foldr
      (fun i n => 256 * n + ones (readFloat s 64 rn >>> (8 * i) % 256)) 0)
  | .addv rd rn =>
    writeFloat (nextPc s) rd ((List.range 8).foldl
      (fun sum i => sum + readFloat s 64 rn >>> (8 * i)) 0 % 256)
  | .umov rd rn => writeReg (nextPc s) rd (BitVec.ofNat 64 (readFloat s 8 rn))

/-- Fetch, decode and run the instruction at the PC. `none` means the fetch
missed or the word does not decode in this cut. -/
def step (s : State) : Option State :=
  match s.code s.pc.toNat with
  | none => none
  | some w => match decode w with
    | none => none
    | some i => some (exec s i)

end A64

end -- public section
