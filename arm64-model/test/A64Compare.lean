-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0
module

import A64
import A64Test.Replay
public meta import Lean

/-! `a64-compare RECORDS`: compares what record.c saw a processor do with the model, line by line, and
wants at least one line of every instruction that the model has. -/

open Lean Elab Term in
/-- The names of the constructors of a type. -/
elab "constructors% " type:ident : term => do
  let some (.inductInfo info) := (← getEnv).find? (← realizeGlobalConstNoOverload type)
    | throwError "not an inductive type"
  return toExpr (info.ctors.map fun (name : Name) => name.getString!)

def instructions : List String := constructors% A64.Instr

/-- What the lines of one instruction gave. -/
structure Tally where
  lines : Nat := 0
  wrong : Nat := 0
  first : String := ""

partial def compareLines (h : IO.FS.Stream) (tallies : List (String × Tally)) :
    IO (List (String × Tally)) := do
  let line := (← h.getLine).trimAsciiEnd.toString
  if line.isEmpty then return tallies
  let id :: _ :: name :: _ := line.splitOn "\t" | throw <| .userError s!"not a recording: {line}"
  unless instructions.contains name do throw <| .userError s!"{id}: the model has no {name}"
  let result := A64Test.Hardware.replay line
  compareLines h <| tallies.map fun (n, t) =>
    if n != name then (n, t)
    else match result with
      | .ok _ => (n, { t with lines := t.lines + 1 })
      | .error why =>
        (n, ⟨t.lines + 1, t.wrong + 1, if t.wrong == 0 then s!"{id}: {why}" else t.first⟩)

public def main : List String → IO UInt32
  | [path] => do
    let tallies ← IO.FS.withFile path .read fun h =>
      compareLines (.ofHandle h) (instructions.map (·, {}))
    let mut bad := 0
    for (name, t) in tallies do
      if t.lines == 0 then IO.println s!"NOT RUN  {name}"
      if t.wrong != 0 then IO.println s!"DIFFERS  {name} in {t.wrong} of {t.lines}, first {t.first}"
      if t.lines == 0 || t.wrong != 0 then bad := bad + 1
    let lines := tallies.foldl (fun n t => n + t.2.lines) 0
    IO.println s!"{tallies.length} instructions compared in {lines} runs; {bad} differ or did not run"
    return if bad == 0 then 0 else 1
  | _ => do
    IO.eprintln "usage: a64-compare RECORDS"
    return 2
