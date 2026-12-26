-- SPDX-License-Identifier: Apache-2.0
module

public import A64

/-! Compare one line of text captured by ../hardware/record.c with the model. No native code is run
here. Each line starts from a fresh machine state. -/

public section

namespace A64Test.Hardware
open A64

abbrev Check := Except String

def hex (width : Nat) (s : String) : Check Nat := do
  unless s.length == width do throw s!"expected hex width {width}, got '{s}'"
  let mut n := 0
  for c in s.toList do
    if c.isDigit then n := n * 16 + (c.toNat - '0'.toNat)
    else if 'a' ≤ c && c ≤ 'f' then n := n * 16 + (c.toNat - 'a'.toNat + 10)
    else throw s!"bad hex digit in '{s}'"
  return n

-- Only registers touched by the test or changed by the hardware are printed.
-- Unlisted x and v registers start at zero. SP starts at DEFAULT_SP in record.c.
-- `fpsr` holds the flags that say how a floating-point result came about. The
-- model has none, so its value isn't compared.
def registers (s : String) : Check (List (String × Nat)) := do
  let mut fields : List (String × Nat) := []
  for field in s.splitOn " " do
    let [name, value] := field.splitOn "=" | throw s!"bad register field '{field}'"
    if fields.any (fun p => p.1 == name) then throw s!"duplicate {name}"
    unless ["nzcv", "sp", "pc", "fpsr"].contains name do
      let some i := (name.drop 1).toString.toNat? | throw s!"unknown register {name}"
      unless name == s!"x{i}" && i < 31 || name == s!"v{i}" && i < 32 do throw s!"unknown register {name}"
    let width := if name == "nzcv" then 1 else if name == "fpsr" then 8 else if name.startsWith "v" then 32 else 16
    let n ← hex width value
    fields := (name, n) :: fields
  for name in ["nzcv", "pc"] do
    unless fields.any (fun p => p.1 == name) do throw s!"missing {name}"
  return fields

def get (regs : List (String × Nat)) (name : String) : Nat :=
  (regs.lookup name).getD (if name == "sp" then 0x300000001080 else 0)

-- The model keys 64-bit words by aligned address. All accesses stay in the
-- same 256-byte window.
def base : Nat := 0x300000001000

def memory (s : String) : Check (Array Word) := do
  unless s.length == 512 do throw "expected 256 bytes of memory"
  let mut words := #[]
  for i in [:32] do
    let mut word := 0
    for j in [:8] do
      let byte ← hex 2 ((s.drop (16 * i + 2 * j)).take 2).toString
      word := word + byte * 256 ^ j
    words := words.push (BitVec.ofNat 64 word)
  return words

def showHex (n : Nat) : String := "0x" ++ String.ofList (Nat.toDigits 16 n)

def compareValue (name : String) (expected actual : Nat) : Check Unit := do
  unless expected == actual do
    throw s!"{name} expected {showHex expected}, got {showHex actual}"

def replay (line : String) : Check Unit := do
  let [_, kind, _, _, word, input, memIn, output, memOut, ended] := line.splitOn "\t"
    | throw "expected ten fields"
  let insn ← hex 8 word
  let before ← registers input
  let after ← registers output
  for (name, _) in before do
    unless (after.lookup name).isSome do throw s!"missing output {name}"
  let (initial, expected) ← match kind, memIn, memOut with
    | "memory", _, _ => do
      let ["300000001000", bytes] := memIn.splitOn ":" | throw "bad memory window"
      pure (← memory bytes, ← memory memOut)
    | "integer", "-", "-" | "float", "-", "-" | "control", "-", "-" => pure (#[], #[])
    | _, _, _ => throw "unexpected class or memory fields"
  -- A branch may also go to an address where nothing is mapped: the fault comes from the fetch there.
  unless ended == "ok" || kind == "control" && ended.startsWith "SIGSEGV:" &&
      ended.endsWith s!":{String.ofList (Nat.toDigits 16 (get after "pc"))}" do
    throw s!"the processor ended with {ended}"
  let pc := get before "pc"
  unless pc == 0x200000000800 do throw "wrong initial PC"
  let f := get before "nzcv"
  let state : State := {
    regs := fun i => BitVec.ofNat 64 (get before s!"x{i.val}")
    vregs := fun i => BitVec.ofNat 128 (get before s!"v{i.val}")
    sp := BitVec.ofNat 64 (get before "sp")
    pc := BitVec.ofNat 64 pc
    code := fun a => if a == pc then some (BitVec.ofNat 32 insn) else none
    mem := fun a => if a ≥ base && a % 8 == 0 then initial[(a - base) / 8]? else none
    flags := ⟨f.testBit 3, f.testBit 2, f.testBit 1, f.testBit 0⟩ }
  let some result := step state | throw s!"fetch or decode failed for {word}"
  for i in [:31] do
    compareValue s!"x{i}" (get after s!"x{i}") (result.regs (Fin.ofNat 32 i)).toNat
  for i in [:32] do
    compareValue s!"v{i}" (get after s!"v{i}") (result.vregs (Fin.ofNat 32 i)).toNat
  compareValue "sp" (get after "sp") result.sp.toNat
  compareValue "pc" (get after "pc") result.pc.toNat
  let ⟨n, z, c, v⟩ := result.flags
  compareValue "nzcv" (get after "nzcv") (8 * n.toNat + 4 * z.toNat + 2 * c.toNat + v.toNat)
  for i in [:expected.size] do
    let addr := base + 8 * i
    let some actual := result.mem addr | throw s!"unmapped memory at {showHex addr}"
    compareValue s!"memory at {showHex addr}" expected[i]!.toNat actual.toNat

end A64Test.Hardware

end -- public section
