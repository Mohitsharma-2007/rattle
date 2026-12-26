-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0
import X86.Cycle
import X86User.Exec.PlainHost
import X86User.Exec.SystemRegs

/-! Runs one instruction of the model, and answers what it asks as a process with one thread sees it. -/

namespace X86.Compare
open X86.User

/-- Where record.c puts the memory that instructions use, and their code. -/
def dataBase : Nat := 0x10000000
def dataBytes : Nat := 256
def codeBase : Nat := 0x20000000
def codeBytes : Nat := 4096
def codeStart : Nat := codeBase + 0x800

/-- A state as record.c writes it: what user code sees. -/
structure State where
  gpr : Array Nat
  rip : Nat
  flags : Nat
  mxcsr : Nat
  ymm : Array Nat
  memory : ByteArray

/-- The processor whose features are those of x86-64-v3. `open_` is what it computes wherever the
manual leaves a result undefined: bits that differ between two such processors are undefined. -/
def cpuWith (amd open_ : Bool) : CpuModel :=
  { plainCpu (if amd then .measured .zen3 else .manual) 0 with
    result := fun _ n _ => if open_ then .allOnes n else 0#n }

def startRegs (s : State) : Regs :=
  let data := Segment.flatData (.ofBits 0x2B#16) ring3
  { user :=
      { gpr := s.gpr.zipIdx.foldl (fun t x => t.set (.ofNumber x.2) (.ofNat 64 x.1)) (.const 0#64)
        rip := .ofNat 64 s.rip, flags := .ofBits (.ofNat 64 s.flags), systemFlags := .ofBits 0x202#64
        cs := .flatCode64 (.ofBits 0x33#16) ring3
        ss := data, ds := data, es := data, fs := data, gs := data
        vec := s.ymm.zipIdx.foldl (fun t x => t.set (.ofNat 5 x.2) (.ofNat 512 x.1)) (.const 0#512)
        mask := .const 0#64, x87 := .initial, mxcsr := .ofBits (.ofNat 32 s.mxcsr)
        tiles := .initial, pkru := 0#32, ssp := 0#64 }
    system := (plainHost 0 .manual).systemRegs 0
    hidden := .initial }

/-- How the instruction ended. -/
inductive Outcome
  | done (r : Regs) (memory : ByteArray)
  /-- With the registers as the fault leaves them. -/
  | fault (vector : Nat) (r : Regs) (memory : ByteArray)
  /-- The model says nothing of it, or asks for what this program doesn't answer. -/
  | none (why : String)
  deriving Inhabited

def unmodelled : Unmodelled → String
  | .instruction => "the model has no such instruction"
  | .memory => "the model is stuck on memory"
  | .system => "the model is stuck on a system feature"
  | .staleCode => "the model is stuck on changed code"
  | .controlBlock => "the model is stuck on a guest"

/-- The memory of a run, and how it answers what the model leaves open: from `script` as long as it
lasts, and then with zero. `asked` has each answer with the largest one that was possible, last first. -/
structure World where
  memory : ByteArray
  code : ByteArray
  saved : Regs
  script : List Nat
  asked : List (Nat × Nat)

namespace World

def byte (w : World) (a : PAddr) : Option Byte :=
  if dataBase ≤ a ∧ a < dataBase + dataBytes then some (.ofNat 8 (w.memory.get! (a - dataBase)).toNat)
  else if codeBase ≤ a ∧ a < codeBase + codeBytes then
    some (if a < codeStart then 0xCC#8 else .ofNat 8 ((w.code.data.getD (a - codeStart) 0xCC).toNat))
  else none

def write (w : World) (bytes : Bytes) : Option World := do
  let mut memory := w.memory
  for (a, b) in bytes do
    unless dataBase ≤ a ∧ a < dataBase + dataBytes do failure
    memory := memory.set! (a - dataBase) (.ofNat b.toNat)
  return { w with memory }

def decide (w : World) (most : Nat) : Nat × World :=
  if most == 0 then (0, w)
  else
    let (x, rest) := match w.script with
      | [] => (0, [])
      | x :: rest => (min x most, rest)
    (x, { w with script := rest, asked := (x, most) :: w.asked })

end World

/-- More open numbers than these are never tried one by one. -/
def mostAnswers : Nat := 64

partial def drive (profile : Profile) (w : World) : Prog Regs → Outcome × World
  | .ret r => (.done r w.memory, w)
  | .exit (.raise e) => (.fault e.vector.toNat w.saved w.memory, w)
  | .exit (.stop _) => (.none "the model stops the processor", w)
  | .exit .resume => (.none "the model changes to another program", w)
  | .exit (.stuck why) => (.none (unmodelled why), w)
  | .ask (.any most) k =>
    if most > mostAnswers then (.none "the model leaves a large number open", w)
    else
      let (x, w) := w.decide most
      drive profile w (k x)
  -- An undefined result is the processor's function of the inputs: `cpuWith` has it.
  | .ask (.choice (.free _)) k => drive profile w (k false)
  | .ask (.choice d) k => match profile d with
    | .never => drive profile w (k false)
    | .always => drive profile w (k true)
    | .may =>
      let (x, w) := w.decide 1
      drive profile w (k (x == 1))
  -- One flat address space, whose pages allow everything.
  | .ask (.translate la _) k => drive profile w (k (.ok la.toNat))
  | .ask (.translatePhysical a _) k => drive profile w (k (.ok a))
  | .ask (.fetch loc) k => match loc.mapM w.byte with
    | some bytes => drive profile w (k (some bytes))
    | none => (.none "code outside the page", w)
  | .ask (.load loc) k => match loc.mapM w.byte with
    | some bytes => drive profile w (k (.ofBytes _ bytes))
    | none => (.none "a load outside the memory", w)
  | .ask (.store _ bytes) k => match w.write bytes with
    | some w => drive profile w (k ())
    | none => (.none "a store outside the memory", w)
  | .ask (.rmw _ loc f) k => match loc.mapM w.byte with
    | some bytes =>
      let old := .ofBytes _ bytes
      match w.write (loc.place (f old)) with
      | some w => drive profile w (k old)
      | none => (.none "a store outside the memory", w)
    | none => (.none "a load outside the memory", w)
  | .ask (.fence _) k => drive profile w (k ())
  | .ask (.persist f) k => drive profile { w with saved := f w.saved } (k ())
  | .ask (.changeTlb _) k => drive profile w (k ())
  | .ask .readApic _ | .ask (.writeApic _) _ => (.none "the model asks the interrupt controller", w)
  | .ask (.platform _) _ => (.none "the model asks the platform", w)
  | .ask (.virt _) _ => (.none "the model asks a host", w)

/-- The next script after a run that was asked `asked`, or none if every way was tried. -/
def nextScript : List (Nat × Nat) → Option (List Nat)
  | [] => none
  | (x, most) :: before =>
    if x < most then some ((before.map (·.1)).reverse ++ [x + 1]) else nextScript before

/-- One run of the instruction `code` from `s`. -/
def runOnce (cpu : CpuModel) (code : ByteArray) (s : State) (script : List Nat) : Outcome × World :=
  let r := startRegs s
  drive (cpu.profile .manual) ⟨s.memory, code, r, script, []⟩ (instructionCycle.run cpu r)

end X86.Compare
