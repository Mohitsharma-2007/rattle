-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0
module

public import PTXModel.Memory

@[expose] public section

namespace PTXModel

/-- PTX memory address space modeled at CTA granularity. -/
inductive MemSpace
  | global
  | shared
deriving DecidableEq, Repr

/-- PTX memory ordering scope for scoped atomic operations. -/
inductive AtomScope
  | cta
  | gpu
  | sys
deriving DecidableEq, Repr

/-- Registers used by the CTA-level barrier, shared-memory, and atomic model. -/
inductive CtaReg
  | tid
  | stride
  | idx
  | count
  | sAddr
  | gAddr
  | tmp0
  | tmp1
  | acc
  | p
  | old
deriving DecidableEq, Repr

/-- Values stored in CTA thread registers. -/
inductive CtaValue
  | u32 (n : UInt32)
  | f32 (x : Float32)
  | boolean (b : Bool)
deriving DecidableEq

/-- Association-list register file for one CTA thread. -/
abbrev CtaRegs := List (CtaReg × CtaValue)

/-- Look up a register; absent registers default to `.u32 0`, matching `Syntax.getReg`. -/
def getCtaReg (regs : CtaRegs) (r : CtaReg) : CtaValue :=
  match regs with
  | [] => .u32 0
  | (r', v) :: rest =>
    if r = r' then v else getCtaReg rest r

/-- Update or insert a register binding. -/
def setCtaReg (r : CtaReg) (v : CtaValue) (regs : CtaRegs) : CtaRegs :=
  match regs with
  | [] => [(r, v)]
  | (r', oldVal) :: rest =>
    if r = r' then (r, v) :: rest
    else (r', oldVal) :: setCtaReg r v rest

def getCtaU32 (regs : CtaRegs) (r : CtaReg) : Option UInt32 :=
  match getCtaReg regs r with
  | .u32 n => some n
  | _ => none

def getCtaF32 (regs : CtaRegs) (r : CtaReg) : Option Float32 :=
  match getCtaReg regs r with
  | .f32 x => some x
  | _ => none

def getCtaBool (regs : CtaRegs) (r : CtaReg) : Option Bool :=
  match getCtaReg regs r with
  | .boolean b => some b
  | _ => none

/-- Separate finite memory of 32-bit unsigned integer cells for exact atomic counters,
kept alongside `Memory` (`List Float32`) so binary32 representation stays exact. -/
abbrev AtomMem := List UInt32

def loadAtomCell : Nat → AtomMem → Option UInt32
  | 0, x :: _ => some x
  | n + 1, _ :: rest => loadAtomCell n rest
  | _, [] => none

def storeAtomCell : Nat → UInt32 → AtomMem → Option AtomMem
  | 0, value, _ :: rest => some (value :: rest)
  | 0, _, [] => none
  | n + 1, value, x :: rest => do
      let tail ← storeAtomCell n value rest
      pure (x :: tail)
  | _, _, [] => none

/-- Aligned 4-byte atomic cell load. -/
def loadAtomU32 (mem : AtomMem) (address : UInt32) : Option UInt32 := do
  let index ← byteIndex address
  loadAtomCell index mem

/-- Aligned 4-byte atomic cell store without growing `mem`. -/
def storeAtomU32 (mem : AtomMem) (address : UInt32) (value : UInt32) : Option AtomMem := do
  let index ← byteIndex address
  storeAtomCell index value mem

inductive VoteMode
  | all
  | any
deriving DecidableEq, Repr

inductive ShflMode
  | up
  | down
  | bfly
  | idx
deriving DecidableEq, Repr

/-- CTA instructions include shared memory, barriers, scoped atomics and
full-mask warp operations. Shuffle operands b and c are immediates. -/
inductive CtaInstr
  | movU32 (dst : CtaReg) (imm : UInt32)
  | addU32 (dst lhs rhs : CtaReg)
  | mulU32Imm (dst src : CtaReg) (imm : UInt32)
  | shrU32Imm (dst src : CtaReg) (shift : UInt32)
  | setpLtU32 (dst lhs rhs : CtaReg)
  | setpGeU32 (dst lhs rhs : CtaReg)
  | braIf (cond : CtaReg) (target : Nat)
  | addF32 (dst lhs rhs : CtaReg)
  | ldGlobalF32 (dst addr : CtaReg)
  | stGlobalF32 (addr src : CtaReg)
  | ldSharedF32 (dst addr : CtaReg)
  | stSharedF32 (addr src : CtaReg)
  | vote (mode : VoteMode) (dst src : CtaReg)
  | shfl (mode : ShflMode) (dst src : CtaReg) (b c : UInt32)
  | barSync (barrierId : UInt32)
  | atomAddU32 (scope : AtomScope) (space : MemSpace) (dst addr src : CtaReg)
  | ret
deriving DecidableEq, Repr

/-- Access classification recorded in CTA phase-scoped traces. -/
inductive CtaAccessKind
  | read
  | write
  | atomicReadWrite (scope : AtomScope)
deriving DecidableEq, Repr

def CtaAccessKind.isRead : CtaAccessKind → Bool
  | .read => true
  | _ => false

def CtaAccessKind.isAtomic : CtaAccessKind → Bool
  | .atomicReadWrite _ => true
  | _ => false

/-- One memory access event tagged with its address space and barrier phase. -/
structure CtaAccessEvent where
  threadIdx : UInt32
  space : MemSpace
  address : UInt32
  kind : CtaAccessKind
  phase : Nat
deriving DecidableEq, Repr

/-- Errors raised by phase-locked CTA execution. -/
inductive CtaError
  | divergentBarrier (phase : Nat)
  | outOfFuel
  | trap (threadIdx : UInt32)
deriving DecidableEq, Repr

/-- Per-thread execution state inside a CTA. -/
structure CtaThreadState where
  threadIdx : UInt32
  regs : CtaRegs
  pc : Nat
  halted : Bool
  waitingBarrier : Option UInt32

/-- Final state returned when a CTA finishes all phases with uniform barriers. -/
structure CtaResult where
  globalMem : Memory
  sharedMem : Memory
  atomMem : AtomMem
  trace : List CtaAccessEvent
  phases : Nat

/-- Look up a CTA instruction without relying on partial indexing. -/
def ctaInstructionAt : Nat → List CtaInstr → Option CtaInstr
  | 0, instr :: _ => some instr
  | n + 1, _ :: rest => ctaInstructionAt n rest
  | _, [] => none

/-- Initial register file for thread `tid` inside a CTA. -/
def initialCtaRegs (tid : UInt32) : CtaRegs :=
  [(.tid, .u32 tid)]

def mkCtaThreads (remaining nextTid : Nat) : List CtaThreadState :=
  match remaining with
  | 0 => []
  | r + 1 =>
    let tid := UInt32.ofNat nextTid
    { threadIdx := tid
      regs := initialCtaRegs tid
      pc := 0
      halted := false
      waitingBarrier := none } :: mkCtaThreads r (nextTid + 1)

/-- Execute a single-thread instruction. Collectives wait for their peers. -/
def stepCta (code : List CtaInstr) (phase : Nat)
    (ts : CtaThreadState) (gmem smem : Memory) (amem : AtomMem) :
    Option (CtaThreadState × Memory × Memory × AtomMem × Option CtaAccessEvent) := do
  let instr ← ctaInstructionAt ts.pc code
  match instr with
  | .movU32 dst imm =>
      pure ({ ts with regs := setCtaReg dst (.u32 imm) ts.regs, pc := ts.pc + 1 }, gmem, smem, amem, none)
  | .addU32 dst lhs rhs =>
      let left ← getCtaU32 ts.regs lhs
      let right ← getCtaU32 ts.regs rhs
      pure ({ ts with regs := setCtaReg dst (.u32 (left + right)) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem, none)
  | .mulU32Imm dst src imm =>
      let value ← getCtaU32 ts.regs src
      pure ({ ts with regs := setCtaReg dst (.u32 (value * imm)) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem, none)
  | .shrU32Imm dst src shift =>
      let value ← getCtaU32 ts.regs src
      -- Match PTX `shr.u32`: shifts >= 32 produce 0 instead of masking modulo 32.
      let shifted := if shift >= 32 then 0 else value >>> shift
      pure ({ ts with regs := setCtaReg dst (.u32 shifted) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem, none)
  | .setpLtU32 dst lhs rhs =>
      let left ← getCtaU32 ts.regs lhs
      let right ← getCtaU32 ts.regs rhs
      pure ({ ts with regs := setCtaReg dst (.boolean (left < right)) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem, none)
  | .setpGeU32 dst lhs rhs =>
      let left ← getCtaU32 ts.regs lhs
      let right ← getCtaU32 ts.regs rhs
      pure ({ ts with regs := setCtaReg dst (.boolean (left >= right)) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem, none)
  | .braIf cond target =>
      let take ← getCtaBool ts.regs cond
      let nextPc := if take then target else ts.pc + 1
      pure ({ ts with pc := nextPc }, gmem, smem, amem, none)
  | .addF32 dst lhs rhs =>
      let left ← getCtaF32 ts.regs lhs
      let right ← getCtaF32 ts.regs rhs
      pure ({ ts with regs := setCtaReg dst (.f32 (left + right)) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem, none)
  | .ldGlobalF32 dst addr =>
      let address ← getCtaU32 ts.regs addr
      let value ← loadF32 gmem address
      let ev : CtaAccessEvent := { threadIdx := ts.threadIdx, space := .global, address, kind := .read, phase }
      pure ({ ts with regs := setCtaReg dst (.f32 value) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem, some ev)
  | .stGlobalF32 addr src =>
      let address ← getCtaU32 ts.regs addr
      let value ← getCtaF32 ts.regs src
      let gmem' ← storeF32 gmem address value
      let ev : CtaAccessEvent := { threadIdx := ts.threadIdx, space := .global, address, kind := .write, phase }
      pure ({ ts with pc := ts.pc + 1 }, gmem', smem, amem, some ev)
  | .ldSharedF32 dst addr =>
      let address ← getCtaU32 ts.regs addr
      let value ← loadF32 smem address
      let ev : CtaAccessEvent := { threadIdx := ts.threadIdx, space := .shared, address, kind := .read, phase }
      pure ({ ts with regs := setCtaReg dst (.f32 value) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem, some ev)
  | .stSharedF32 addr src =>
      let address ← getCtaU32 ts.regs addr
      let value ← getCtaF32 ts.regs src
      let smem' ← storeF32 smem address value
      let ev : CtaAccessEvent := { threadIdx := ts.threadIdx, space := .shared, address, kind := .write, phase }
      pure ({ ts with pc := ts.pc + 1 }, gmem, smem', amem, some ev)
  | .atomAddU32 scope space dst addr src =>
      let address ← getCtaU32 ts.regs addr
      let inc ← getCtaU32 ts.regs src
      let oldVal ← loadAtomU32 amem address
      let amem' ← storeAtomU32 amem address (oldVal + inc)
      let ev : CtaAccessEvent :=
        { threadIdx := ts.threadIdx, space, address, kind := .atomicReadWrite scope, phase }
      pure ({ ts with regs := setCtaReg dst (.u32 oldVal) ts.regs, pc := ts.pc + 1 },
        gmem, smem, amem', some ev)
  | .barSync _ | .ret | .vote .. | .shfl .. => none

/-- Run one thread until a collective or return. Fuel bounds this segment. -/
def runThreadPhase (code : List CtaInstr) (phase : Nat)
    (ts : CtaThreadState) (gmem smem : Memory) (amem : AtomMem)
    (revTrace : List CtaAccessEvent) :
    Nat → Except CtaError (CtaThreadState × Memory × Memory × AtomMem × List CtaAccessEvent)
  | 0 => .error .outOfFuel
  | fuel + 1 =>
    if ts.halted || ts.waitingBarrier.isSome then .ok (ts, gmem, smem, amem, revTrace)
    else
      match ctaInstructionAt ts.pc code with
      | none => .error (.trap ts.threadIdx)
      | some .ret =>
          .ok ({ ts with halted := true, waitingBarrier := none }, gmem, smem, amem, revTrace)
      | some (.barSync barrierId) =>
          .ok ({ ts with waitingBarrier := some barrierId }, gmem, smem, amem, revTrace)
      | some (.vote ..) | some (.shfl ..) =>
          .ok (ts, gmem, smem, amem, revTrace)
      | some _ =>
          match stepCta code phase ts gmem smem amem with
          | none => .error (.trap ts.threadIdx)
          | some (ts', gmem', smem', amem', evOpt) =>
              let revTrace' :=
                match evOpt with
                | some ev => ev :: revTrace
                | none => revTrace
              runThreadPhase code phase ts' gmem' smem' amem' revTrace' fuel

/-- Run every thread in the CTA sequentially within the current barrier phase. -/
def runThreadsPhase (code : List CtaInstr) (phase : Nat) (phaseFuel : Nat)
    (threads : List CtaThreadState) (gmem smem : Memory) (amem : AtomMem)
    (revTrace : List CtaAccessEvent) :
    Except CtaError (List CtaThreadState × Memory × Memory × AtomMem × List CtaAccessEvent) :=
  match threads with
  | [] => .ok ([], gmem, smem, amem, revTrace)
  | ts :: rest => do
      let (ts', gmem', smem', amem', revTrace') ←
        runThreadPhase code phase ts gmem smem amem revTrace phaseFuel
      let (rest', gmem'', smem'', amem'', revTrace'') ←
        runThreadsPhase code phase phaseFuel rest gmem' smem' amem' revTrace'
      .ok (ts' :: rest', gmem'', smem'', amem'', revTrace'')

/-- PTX shfl.sync.b32. Crossing the segment bound selects the caller's own lane. -/
def shflSource (mode : ShflMode) (lane b c : UInt32) : UInt32 :=
  let offset := b &&& 31
  let mask := (c >>> 8) &&& 31
  let base := lane &&& mask
  let bound := base ||| (c &&& 31 &&& ~~~mask)
  let src := match mode with
    | .up => lane - offset
    | .down => lane + offset
    | .bfly => lane ^^^ offset
    | .idx => base ||| (offset &&& ~~~mask)
  let valid : Bool := match mode with
    | .up => offset <= lane && src >= bound
    | _ => src <= bound
  if valid then src else lane

/-- A thread that stopped in runThreadPhase without returning or reaching bar.sync
is waiting at a warp instruction. -/
def CtaThreadState.atWarpOp (t : CtaThreadState) : Bool :=
  !t.halted && t.waitingBarrier.isNone

/-- All live lanes must reach the same instruction. Keep exited lanes in their
original slots for shuffle addressing, but exclude them from both votes. -/
def resumeWarp (code : List CtaInstr) (warp : List CtaThreadState) :
    Except CtaError (List CtaThreadState) := do
  let some first := warp.find? CtaThreadState.atWarpOp | return warp
  if let some other := warp.find? (fun t => !t.halted && t.pc != first.pc) then
    throw (.trap other.threadIdx)
  let write (t : CtaThreadState) (dst : CtaReg) (v : CtaValue) :=
    { t with regs := setCtaReg dst v t.regs, pc := t.pc + 1 }
  match ctaInstructionAt first.pc code with
  | some (.vote mode dst src) =>
      let mut result := mode == .all
      for t in warp do
        if t.halted then continue
        let some p := getCtaBool t.regs src | throw (.trap t.threadIdx)
        result := match mode with
          | .all => result && p
          | .any => result || p
      return warp.map fun t => if t.halted then t else write t dst (.boolean result)
  | some (.shfl mode dst src b c) =>
      -- Read every source from the pre-instruction state, even when dst = src.
      warp.mapM fun t => do
        if t.halted then return t
        let lane := shflSource mode (t.threadIdx % 32) b c
        let some peer := warp[lane.toNat]? | throw (.trap t.threadIdx)
        if peer.halted then throw (.trap t.threadIdx)
        match getCtaReg peer.regs src with
        | .boolean _ => throw (.trap peer.threadIdx)
        | v => return write t dst v
  | _ => throw (.trap first.threadIdx)

/-- Classification of thread exit states at the end of a CTA phase. -/
inductive PhaseOutcome
  | allHalted
  | barrier (id : UInt32)
  | divergent
deriving DecidableEq, Repr

def allThreadsHalted : List CtaThreadState → Bool
  | [] => true
  | ts :: rest => ts.halted && allThreadsHalted rest

def allThreadsAtBarrier (bid : UInt32) : List CtaThreadState → Bool
  | [] => true
  | ts :: rest => !ts.halted && ts.waitingBarrier == some bid && allThreadsAtBarrier bid rest

/-- Enforce barrier uniformity: all threads must either hit `.ret` together
or hit `.barSync id` with the exact same `id`. -/
def classifyPhaseThreads (threads : List CtaThreadState) : PhaseOutcome :=
  match threads with
  | [] => .allHalted
  | ts :: rest =>
    if ts.halted then
      if allThreadsHalted rest then .allHalted else .divergent
    else
      match ts.waitingBarrier with
      | some bid =>
        if allThreadsAtBarrier bid rest then .barrier bid else .divergent
      | none => .divergent

/-- Advance every thread past the synchronized `bar.sync`. -/
def releaseBarrier (threads : List CtaThreadState) : List CtaThreadState :=
  threads.map fun ts => { ts with pc := ts.pc + 1, waitingBarrier := none }

def runCtaPhasesLoop (code : List CtaInstr) (phaseFuel : Nat)
    (phase : Nat) (threads : List CtaThreadState)
    (gmem smem : Memory) (amem : AtomMem)
    (revTrace : List CtaAccessEvent) :
    Nat → Except CtaError CtaResult
  | 0 => .error .outOfFuel
  | remPhases + 1 => do
      let (threads', gmem', smem', amem', revTrace') ←
        runThreadsPhase code phase phaseFuel threads gmem smem amem revTrace
      -- Warp operations do not order memory or start a new CTA barrier phase.
      if threads'.any CtaThreadState.atWarpOp then
        let warps := threads'.splitBy fun a b => a.threadIdx / 32 == b.threadIdx / 32
        let resumed ← warps.flatMapM (resumeWarp code)
        return ← runCtaPhasesLoop code phaseFuel phase resumed
          gmem' smem' amem' revTrace' remPhases
      match classifyPhaseThreads threads' with
      | .allHalted =>
          .ok { globalMem := gmem'
                sharedMem := smem'
                atomMem := amem'
                trace := revTrace'.reverse
                phases := phase + 1 }
      | .barrier _ =>
          runCtaPhasesLoop code phaseFuel (phase + 1) (releaseBarrier threads')
            gmem' smem' amem' revTrace' remPhases
      | .divergent =>
          .error (.divergentBarrier phase)

/-- Phase-locked CTA execution starting all `blockDimX` threads at `pc = 0`, `phase = 0`.
Rejects `blockDimX == 0` with `.trap 0` and checks barrier uniformity at every phase boundary.
Both `phaseFuel` and `maxPhases` are recursion budgets for interpretability, not threat-model
assumptions or hardware guarantees. -/
def runCtaPhased (code : List CtaInstr) (blockDimX : UInt32)
    (globalMem sharedMem : Memory) (atomMem : AtomMem)
    (phaseFuel : Nat := 64) (maxPhases : Nat := 64) : Except CtaError CtaResult :=
  if blockDimX == 0 then .error (.trap 0)
  else
    let threads := mkCtaThreads blockDimX.toNat 0
    runCtaPhasesLoop code phaseFuel 0 threads globalMem sharedMem atomMem [] maxPhases

/-- Two CTA memory access events conflict (form a phase-scoped data race) iff they occur in
the same barrier phase, the same address space, distinct threads, and the same byte address,
and are neither both non-atomic reads nor both atomic operations.

Note: treating `bothAtomic` as race-free captures CTA-local atomic counter updates; full PTX
memory consistency additionally requires compatible scopes (`cta` / `gpu` / `sys`) for
inter-CTA or host visibility (not modeled here). -/
def ctaConflicts (e1 e2 : CtaAccessEvent) : Bool :=
  let bothRead := e1.kind.isRead && e2.kind.isRead
  let bothAtomic := e1.kind.isAtomic && e2.kind.isAtomic
  e1.phase == e2.phase &&
  e1.space == e2.space &&
  e1.threadIdx != e2.threadIdx &&
  e1.address == e2.address &&
  !(bothRead || bothAtomic)

def findCtaConflictWith (e : CtaAccessEvent) : List CtaAccessEvent → Option CtaAccessEvent
  | [] => none
  | other :: rest =>
    if ctaConflicts e other then some other else findCtaConflictWith e rest

/-- Return the first conflicting pair of events in a phase-tagged CTA trace, if any. -/
def findPhaseDataRace : List CtaAccessEvent → Option (CtaAccessEvent × CtaAccessEvent)
  | [] => none
  | e :: rest =>
    match findCtaConflictWith e rest with
    | some other => some (e, other)
    | none => findPhaseDataRace rest

/-- True iff no pair of events in `trace` forms a phase-scoped data race. -/
def checkPhaseRaceFree (trace : List CtaAccessEvent) : Bool :=
  (findPhaseDataRace trace).isNone

/-- Phase-scoped conflict relation is symmetric. -/
theorem ctaConflicts_symm (e1 e2 : CtaAccessEvent) :
    ctaConflicts e1 e2 = ctaConflicts e2 e1 := by
  cases e1 with
  | mk t1 s1 a1 k1 p1 =>
    cases e2 with
    | mk t2 s2 a2 k2 p2 =>
      apply Bool.eq_iff_iff.mpr
      cases k1 <;> cases k2 <;>
        simp [ctaConflicts, CtaAccessKind.isRead, CtaAccessKind.isAtomic] <;>
        exact ⟨fun ⟨⟨⟨hp, hs⟩, ht⟩, ha⟩ => ⟨⟨⟨hp.symm, hs.symm⟩, Ne.symm ht⟩, ha.symm⟩,
               fun ⟨⟨⟨hp, hs⟩, ht⟩, ha⟩ => ⟨⟨⟨hp.symm, hs.symm⟩, Ne.symm ht⟩, ha.symm⟩⟩

/-- A single CTA access event never conflicts with itself. -/
theorem ctaConflicts_irrefl (e : CtaAccessEvent) : ctaConflicts e e = false := by
  simp [ctaConflicts]

/-- Power-of-two test for positive 32-bit block sizes (`1, 2, 4, 8, 16, 32, ...`). -/
def isPowerOfTwo (n : UInt32) : Bool :=
  n > 0 && (n &&& (n - 1)) == 0

/-- Deterministic binary-tree shared-memory sum reduction for power-of-two `blockX`:
each thread loads `global[tid]` into `shared[tid]`, synchronizes, halves `stride` from
`blockX / 2` down to `1` computing `shared[tid] += shared[tid + stride]` with a uniform
`bar.sync 0` after every step, and thread 0 writes `shared[0]` to `global[0]`. -/
def reduceSumCtaCode (blockX : UInt32) : List CtaInstr :=
  [ .mulU32Imm .sAddr .tid 4          -- 0: sAddr = tid * 4
  , .ldGlobalF32 .tmp0 .sAddr         -- 1: tmp0 = global[tid]
  , .stSharedF32 .sAddr .tmp0         -- 2: shared[tid] = tmp0
  , .barSync 0                        -- 3: uniform barrier after shared init
  , .movU32 .stride (blockX / 2)      -- 4: stride = blockX / 2
  , .movU32 .count 1                  -- 5: constant 1
  , .setpLtU32 .p .stride .count      -- 6: p = (stride < 1)
  , .braIf .p 20                      -- 7: skip loop if blockX == 1
  , .setpGeU32 .p .tid .stride        -- 8: loop head: p = (tid >= stride)
  , .braIf .p 16                      -- 9: inactive threads skip to bar.sync 0
  , .addU32 .idx .tid .stride         -- 10: idx = tid + stride
  , .mulU32Imm .gAddr .idx 4          -- 11: gAddr = (tid + stride) * 4
  , .ldSharedF32 .tmp0 .sAddr         -- 12: tmp0 = shared[tid]
  , .ldSharedF32 .tmp1 .gAddr         -- 13: tmp1 = shared[tid + stride]
  , .addF32 .acc .tmp0 .tmp1          -- 14: acc = tmp0 + tmp1
  , .stSharedF32 .sAddr .acc          -- 15: shared[tid] = acc
  , .barSync 0                        -- 16: uniform barrier per reduction step
  , .shrU32Imm .stride .stride 1      -- 17: stride >>= 1
  , .setpGeU32 .p .stride .count      -- 18: p = (stride >= 1)
  , .braIf .p 8                       -- 19: repeat loop while stride >= 1
  , .setpGeU32 .p .tid .count         -- 20: write_out: p = (tid >= 1)
  , .braIf .p 25                      -- 21: non-zero threads return
  , .movU32 .gAddr 0                  -- 22: gAddr = 0
  , .ldSharedF32 .tmp0 .gAddr         -- 23: tmp0 = shared[0]
  , .stGlobalF32 .gAddr .tmp0         -- 24: global[0] = tmp0
  , .ret                              -- 25: exit
  ]

/-- Deliberately racy variant of `reduceSumCtaCode` with the initial `bar.sync 0` removed:
barriers remain uniform, but phase 0 races between `shared[tid]` stores and neighbor loads. -/
def racyReduceSumCtaCode (blockX : UInt32) : List CtaInstr :=
  [ .mulU32Imm .sAddr .tid 4          -- 0
  , .ldGlobalF32 .tmp0 .sAddr         -- 1
  , .stSharedF32 .sAddr .tmp0         -- 2
  , .movU32 .stride (blockX / 2)      -- 3 (missing bar.sync 0!)
  , .movU32 .count 1                  -- 4
  , .setpLtU32 .p .stride .count      -- 5
  , .braIf .p 19                      -- 6
  , .setpGeU32 .p .tid .stride        -- 7
  , .braIf .p 15                      -- 8
  , .addU32 .idx .tid .stride         -- 9
  , .mulU32Imm .gAddr .idx 4          -- 10
  , .ldSharedF32 .tmp0 .sAddr         -- 11
  , .ldSharedF32 .tmp1 .gAddr         -- 12
  , .addF32 .acc .tmp0 .tmp1          -- 13
  , .stSharedF32 .sAddr .acc          -- 14
  , .barSync 0                        -- 15
  , .shrU32Imm .stride .stride 1      -- 16
  , .setpGeU32 .p .stride .count      -- 17
  , .braIf .p 7                       -- 18
  , .setpGeU32 .p .tid .count         -- 19
  , .braIf .p 24                      -- 20
  , .movU32 .gAddr 0                  -- 21
  , .ldSharedF32 .tmp0 .gAddr         -- 22
  , .stGlobalF32 .gAddr .tmp0         -- 23
  , .ret                              -- 24
  ]

/-- Deliberately divergent kernel: even threads hit `bar.sync 0`, odd threads hit `ret`. -/
def divergentBarrierCode : List CtaInstr :=
  [ .shrU32Imm .tmp0 .tid 1           -- 0: tmp0 = tid / 2
  , .mulU32Imm .tmp0 .tmp0 2          -- 1: tmp0 = (tid / 2) * 2
  , .setpLtU32 .p .tmp0 .tid          -- 2: p = ((tid % 2) != 0)
  , .braIf .p 5                       -- 3: odd threads branch to ret
  , .barSync 0                        -- 4: even threads enter bar.sync 0
  , .ret                              -- 5
  ]

/-- Deliberately mismatched barrier ID kernel: thread 0 hits `bar.sync 0`, others hit `bar.sync 1`. -/
def mismatchedBarrierCode : List CtaInstr :=
  [ .movU32 .count 1                  -- 0
  , .setpGeU32 .p .tid .count         -- 1: p = (tid >= 1)
  , .braIf .p 5                       -- 2: tid >= 1 branches to bar.sync 1
  , .barSync 0                        -- 3: tid 0 hits barrier 0
  , .ret                              -- 4
  , .barSync 1                        -- 5: tid >= 1 hits barrier 1
  , .ret                              -- 6
  ]

/-- Every thread atomically increments global atomic counter 0 by 1 with CTA scope. -/
def atomicAddCtaCode : List CtaInstr :=
  [ .movU32 .gAddr 0                  -- 0
  , .movU32 .tmp0 1                   -- 1
  , .atomAddU32 .cta .global .old .gAddr .tmp0 -- 2
  , .ret                              -- 3
  ]

/-- Mixed atomic + non-atomic conflict: thread 0 reads global address 0 non-atomically
while other threads execute `atom.add.u32` on global address 0 in the same phase. -/
def mixedAtomicConflictCode : List CtaInstr :=
  [ .movU32 .gAddr 0                  -- 0
  , .movU32 .count 1                  -- 1
  , .setpGeU32 .p .tid .count         -- 2
  , .braIf .p 6                       -- 3
  , .ldGlobalF32 .tmp1 .gAddr         -- 4: non-atomic read at addr 0
  , .ret                              -- 5
  , .movU32 .tmp0 1                   -- 6
  , .atomAddU32 .cta .global .old .gAddr .tmp0 -- 7: atomic RMW at addr 0
  , .ret                              -- 8
  ]

end PTXModel
