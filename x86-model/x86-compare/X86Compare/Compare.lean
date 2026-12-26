-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0
import X86Compare.Run

/-! What the model allows against what the processor did. -/

namespace X86.Compare

/-- The status flags and the direction flag. -/
def flagMask : Nat := 0xCD5

def gprNames : Array String :=
  #["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13",
    "r14", "r15"]

def memoryNumber (m : ByteArray) : Nat := m.data.foldr (fun b x => x * 256 + b.toNat) 0

/-- What user code can see of a state, as numbers with names. -/
def visible (r : Regs) (memory : ByteArray) : Array (String × Nat) :=
  let gprs := (Array.range 16).map fun i => (gprNames[i]!, (r.gpr.get (.ofNumber i)).toNat)
  let vecs := (Array.range 16).map fun i => (s!"ymm{i}", (r.vec.get (.ofNat 5 i)).toNat % 2 ^ 256)
  gprs ++ #[("rip", r.rip.toNat), ("flags", r.flags.toBits.toNat &&& flagMask),
    ("mxcsr", r.mxcsr.toBits.toNat)] ++ vecs ++ #[("memory", memoryNumber memory)]

def recorded (s : State) : Array (String × Nat) :=
  let gprs := (Array.range 16).map fun i => (gprNames[i]!, s.gpr[i]!)
  let vecs := (Array.range 16).map fun i => (s!"ymm{i}", s.ymm[i]!)
  gprs ++ #[("rip", s.rip), ("flags", s.flags &&& flagMask), ("mxcsr", s.mxcsr)] ++ vecs ++
    #[("memory", memoryNumber s.memory)]

def hex (n : Nat) : String := String.ofList (Nat.toDigits 16 n)

/-- What a comparison found. `agree` has the places with bits that the model leaves undefined. -/
inductive Verdict
  | agree (undefined : List String)
  | differ (why : String)
  deriving Inhabited

/-- Whether the run agrees with what the processor did, for the answers of one script. `zeros` and
`ones` are the same run on two processors that differ wherever the manual leaves a result undefined. -/
def judge (fault : Option Nat) (after : State) (zeros ones : Outcome) : Verdict :=
  let states (r m r' m') := Id.run do
    let mut undefined := []
    let mut wrong := []
    for ((name, x), (_, y), (_, z)) in (visible r m).zip ((visible r' m').zip (recorded after)) do
      let free := x ^^^ y
      if (x ^^^ z) ||| free != free then
        wrong := s!"{name}: the processor has {hex z}, the model {hex x}{
          if free == 0 then "" else s!" with {hex free} undefined"}" :: wrong
      if free != 0 then undefined := name :: undefined
    return if wrong.isEmpty then .agree undefined.reverse
      else .differ (String.intercalate "; " wrong.reverse)
  match zeros, ones, fault with
  | .none why, _, _ | _, .none why, _ => .differ why
  | .done r m, .done r' m', none => states r m r' m'
  | .fault v r m, .fault v' r' m', some seen =>
    if v == seen && v' == seen then states r m r' m'
    else .differ s!"the processor raises exception {seen}, the model {v}"
  | .fault v _ _, _, none => .differ s!"the model raises exception {v}, the processor none"
  | _, .fault v _ _, none => .differ s!"the model may raise exception {v}, the processor raises none"
  | _, _, some seen => .differ s!"the processor raises exception {seen}, the model none"

/-- Ways of one instruction that are tried before the comparer gives up. -/
def mostWays : Nat := 2000

/-- Looks for a way of the model that agrees. If none does, the first one says how they differ. -/
partial def compare (amd : Bool) (code : ByteArray) (before after : State) (fault : Option Nat) :
    Verdict :=
  let zeros := cpuWith amd false
  let ones := cpuWith amd true
  let rec go (ways : Nat) (script : List Nat) (first : Option String) : Verdict :=
    let (x, w) := runOnce zeros code before script
    let (y, _) := runOnce ones code before script
    match judge fault after x y with
    | .agree undefined => .agree undefined
    | .differ why =>
      let first := first.getD why
      match nextScript w.asked with
      | none => .differ first
      | some script =>
        if ways ≥ mostWays then .differ s!"{first} (and {mostWays} other ways of the model differ)"
        else go (ways + 1) script first
  go 1 [] none

end X86.Compare
