-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0
import X86Compare.Compare

/-! `x86-compare FORMS RECORDS`: replays on the model what record.c saw the processor do. -/

open X86.Compare

structure Form where
  name : String
  hex : String
  code : ByteArray
  /-- Why it isn't compared, if it isn't. -/
  skipped : Option String

def digit (c : Char) : Nat := if c.isDigit then c.toNat - 48 else c.toNat - 87

def bytesOf : List Char → List UInt8
  | a :: b :: rest => .ofNat (16 * digit a + digit b) :: bytesOf rest
  | _ => []

def formOf (line : String) : Except String Form :=
  match line.splitOn "\t" with
  | [name, hex, what] =>
    .ok ⟨name, hex, ⟨(bytesOf hex.toList).toArray⟩, if what == "compare" then none else some what⟩
  | _ => .error s!"not a form: {line}"

/-- `count` bytes from `at_` on, the lowest first. -/
def number (b : ByteArray) (at_ count : Nat) : Nat :=
  (List.range count).foldr (fun i x => x * 256 + (b.get! (at_ + i)).toNat) 0

def stateAt (b : ByteArray) (at_ : Nat) : State :=
  { gpr := (Array.range 16).map fun i => number b (at_ + 8 * i) 8
    rip := number b (at_ + 128) 8
    flags := number b (at_ + 136) 8
    mxcsr := number b (at_ + 144) 4
    ymm := (Array.range 16).map fun i => number b (at_ + 152 + 32 * i) 32
    memory := b.extract (at_ + 664) (at_ + 920) }

def stateBytes : Nat := 920
def recordBytes : Nat := 8 + 2 * stateBytes

structure Tally where
  runs : Nat := 0
  faults : Nat := 0
  wrong : Nat := 0
  /-- The first difference, with the number of the input. -/
  first : Option (Nat × String) := none
  undefined : List String := []

/-- The records of a chunk, each with its line and what the comparison gives. -/
def judgeChunk (amd : Bool) (forms : Array Form) (chunk : ByteArray) :
    Array (Nat × Bool × Verdict) :=
  (Array.range (chunk.size / recordBytes)).map fun i =>
    let at_ := i * recordBytes
    let line := number chunk at_ 4
    let fault := number chunk (at_ + 4) 4
    let fault := if fault == 0xFFFFFFFF then none else some fault
    let before := stateAt chunk (at_ + 8)
    let after := stateAt chunk (at_ + 8 + stateBytes)
    let code := (forms[line]?.map (·.code)).getD ⟨#[]⟩
    (line, fault.isSome, compare amd code before after fault)

/-- Reads until `count` bytes are there or the file ends. -/
partial def readFull (h : IO.FS.Handle) (count : Nat) (sofar : ByteArray := .empty) :
    IO ByteArray := do
  if sofar.size ≥ count then return sofar
  let more ← h.read (.ofNat (count - sofar.size))
  if more.isEmpty then return sofar else readFull h count (sofar ++ more)

def workers : Nat := 4

partial def replay (h : IO.FS.Handle) (amd : Bool) (forms : Array Form) (tallies : Array Tally) :
    IO (Array Tally) := do
  let mut tasks := #[]
  for _ in [0:workers] do
    let chunk ← readFull h (256 * recordBytes)
    unless chunk.size % recordBytes == 0 do throw <| .userError "the records end in the middle of one"
    unless chunk.isEmpty do tasks := tasks.push (Task.spawn fun _ => judgeChunk amd forms chunk)
  if tasks.isEmpty then return tallies
  let mut tallies := tallies
  for task in tasks do
    for (line, faulted, verdict) in task.get do
      unless line < tallies.size do throw <| .userError "a record of no form"
      tallies := tallies.modify line fun t =>
        let t := { t with runs := t.runs + 1, faults := t.faults + faulted.toNat }
        match verdict with
        | .agree undefined => { t with undefined := t.undefined ++ undefined.filter (!t.undefined.contains ·) }
        | .differ why => { t with wrong := t.wrong + 1, first := t.first.or (some (t.runs - 1, why)) }
  replay h amd forms tallies

def report (forms : Array Form) (tallies : Array Tally) : IO UInt32 := do
  let mut (runs, compared, wrong, missing) := (0, 0, 0, 0)
  let mut skipped : List (String × List String) := []
  for (f, t) in forms.zip tallies do
    runs := runs + t.runs
    match f.skipped with
    | some why =>
      skipped := match skipped.lookup why with
        | none => skipped ++ [(why, [f.name])]
        | some names => skipped.map fun x => if x.1 == why then (why, names ++ [f.name]) else x
    | none =>
      if t.runs == 0 then
        missing := missing + 1
        IO.println s!"NOT RUN  {f.name} [{f.hex}]"
      else compared := compared + 1
    if let some (input, why) := t.first then
      wrong := wrong + 1
      IO.println s!"DIFFERS  {f.name} [{f.hex}] in {t.wrong} of {t.runs}, first at input {input}: {why}"
    unless t.undefined.isEmpty do
      IO.println s!"undefined  {f.name} [{f.hex}]: {String.intercalate " " t.undefined}"
  for (why, names) in skipped do
    IO.println s!"not compared, {names.length} forms, {why}: {String.intercalate ", " names}"
  IO.println s!"{compared} forms compared in {runs} runs; {wrong} differ, {missing} did not run"
  return if wrong == 0 && missing == 0 && compared != 0 then 0 else 1

def main : List String → IO UInt32
  | [formsPath, recordsPath] => do
    let forms ← (← IO.FS.lines formsPath).mapM fun line => IO.ofExcept (formOf line)
    IO.FS.withFile recordsPath .read fun h => do
      let header ← readFull h 32
      let text (from_ to : Nat) := String.ofList ((header.extract from_ to).toList.map (.ofNat ·.toNat))
      unless header.size == 32 && text 0 7 == "x86cmp1" && number header 24 4 == recordBytes do
        throw <| .userError s!"{recordsPath} has no records of this version"
      let vendor := text 8 20
      IO.println s!"the processor: {vendor} {hex (number header 20 4)}"
      let amd := vendor == "AuthenticAMD"
      report forms (← replay h amd forms (forms.map fun _ => {}))
  | _ => do
    IO.eprintln "usage: x86-compare FORMS RECORDS"
    return 2
