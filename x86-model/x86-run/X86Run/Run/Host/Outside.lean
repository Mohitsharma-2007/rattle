-- Copyright 2026 Anthropic PBC
-- SPDX-License-Identifier: Apache-2.0
import X86User.Linux.External.Marshal
import X86User.Linux.External.Sockets

/-! The host as the outside world: it answers requests by making the call (`host.c`). -/
namespace X86.User.Outside
open Linux

/-- A host thread that makes one call at a time. Each guest thread has its own until it ends. -/
abbrev Line := UInt64

/-- Confines writes to `box`, or to nowhere if it is empty, and opens the lines up to `threads`. The
guest is told that it is `program`, with a stack limit of `stack` bytes, on `cpus` processors. With
`net` its sockets may reach other programs. Call once. -/
@[extern "host_start"]
opaque start (box program : @& String) (stack : UInt64) (net : Bool) (threads cpus : UInt64) :
  BaseIO Unit

/-- Leaves all inherited descriptors but 2 to the guest, so that peers see it close them. -/
@[extern "host_yield"] opaque releaseDescriptors : BaseIO Unit

/-- Ends the runner and the guest, by a signal unless it is zero. -/
@[extern "host_end"] opaque finish (status signal : UInt8) : BaseIO Unit

/-- Ends the call the line is blocked in, as a signal does. Returns as `submit` does. -/
@[extern "host_interrupt"] opaque interrupt (line : Line) : BaseIO Unit

/-- The signals that the runner ignored or blocked when it started. -/
@[extern "host_inherited"] opaque inherited (ignored : Bool) : BaseIO UInt64

/-- New signals for the guest, in 128 bytes each. The last word names a thread or child of `vfork`,
or is zero. -/
@[extern "host_hear"] opaque newSignals : BaseIO ByteArray

/-- Where a request for `clone` leaves the stand-in of the child, past the last line. -/
@[extern "host_lines"] opaque newChild : BaseIO Line

/-- Requests on the line go to the first line of the new stand-in. -/
@[extern "host_attach_vfork_child"] opaque attachVforkChild (line : Line) : BaseIO Unit

/-- If the line has a stand-in of its own, a copy of the runner takes it away. True in the copy. -/
@[extern "host_fork_runner"] opaque forkRunner (line : Line) : BaseIO Bool

/-- Copies of the runner take turns with shared memory. A turn starts with a look for changes. -/
@[extern "host_turn"] opaque sharedMemoryTurn (starts : Bool) : BaseIO Unit

/-- The guest took the signal of a timer. -/
@[extern "host_taken"] opaque timerSignalTaken (timer count : UInt32) : BaseIO Unit

/-- Waits up to `micros` microseconds for the end of the call. -/
@[extern "host_answered"] private opaque answered (line : Line) (micros : UInt32) : BaseIO Bool

/-- The frame may have been written since the last time this was asked. -/
@[extern "host_renewed"] opaque mayBeDirty (frame : UInt64) (page : ByteArray) : BaseIO Bool

/-- This processor's EAX, EBX, ECX or EDX (parts 0 to 3) after CPUID. -/
@[extern "host_cpuid"] opaque cpuid (leaf subleaf : UInt32) (part : UInt8) : BaseIO UInt32

/-- This machine's vDSO, or nothing. -/
@[extern "host_vdso"] opaque vdso : BaseIO ByteArray

@[extern "host_exec"] private opaque become (line : Line) (kept : @& ByteArray) : BaseIO Unit
@[extern "host_room_address"] private opaque roomAddress (line arg : UInt64) : BaseIO UInt64
@[extern "host_put"] private opaque put (line arg : UInt64) (bytes : @& ByteArray) : BaseIO Unit
@[extern "host_get"] private opaque get (line arg size : UInt64) : BaseIO ByteArray
@[extern "host_ask"] private opaque post (line number a b c d e f : UInt64) : BaseIO Unit
@[extern "host_result"] private opaque result (line : Line) : BaseIO UInt64
@[extern "host_raised"] private opaque raised (line : Line) : BaseIO UInt64
@[extern "host_maps"] private opaque maps (number a b : UInt64) (page : @& ByteArray) :
  BaseIO ByteArray

/-- The bytes a line holds for each argument (`ROOM` in `host.c`). -/
private def room : Nat := 2 ^ 23

private def putBytes (line : Line) (arg : Nat) (bytes : List Byte) : BaseIO Unit :=
  put line arg.toUInt64 ⟨((bytes.take room).map UInt8.ofBitVec).toArray⟩

private def getBytes (line : Line) (arg size : Nat) : BaseIO (List Byte) := do
  let bytes ← get line arg.toUInt64 (min size room).toUInt64
  return bytes.toList.map (·.toBitVec)

/-- Puts in room `arg` (address, length) pairs that divide room `data`. -/
private def putPairs (line : Line) (arg data : Nat) (sizes : List Nat) : BaseIO Unit := do
  let address := (← roomAddress line data.toUInt64).toNat
  let ends := sizes.scanl (fun used size => min (used + size) room) 0
  let words := (ends.zip ends.tail).flatMap fun (a, b) => [address + a, b - a]
  putBytes line arg (words.flatMap fun x => (Bits.ofNat 64 x).toBytes)

/-- Puts the header of a message in room 7, and gives the arguments of the call. -/
private def putHeader (line : Line) (receives : Bool) (w : Array UInt64) :
    BaseIO (Array UInt64) := do
  let length ← if receives then (u64At · 0) <$> getBytes line 5 4 else pure w[5]!.toBitVec
  let header := [w[4]!, .ofBitVec length, w[1]!, w[2]!, w[6]!, w[7]!, 0]
  putBytes line 7 (header.flatMap (Bits.toBytes ·.toBitVec))
  return #[w[0]!, ← roomAddress line 7, w[3]!]

/-- Moves what `recvmsg` wrote in the header to the rooms of its parts. -/
private def splitHeader (line : Line) : BaseIO Unit := do
  let header ← getBytes line 7 56
  for (arg, offset) in [(5, 8), (8, 40), (9, 48)] do putBytes line arg (header.drop offset)

/-- Fills the rooms for argument `i`. The data of pairs lie in the room of their count. -/
private def pack (line : Line) (i : Nat) : Param → Arg → BaseIO Unit
  | .cString, .input text | .taskName, .input text => putBytes line i (text ++ [0])
  | .inIovec count, .input data => putBytes line count data
  | .iovcnt pairs, .input data =>
    putPairs line pairs i ((List.range (data.length / 8)).map fun k => (u64At data (8 * k)).toNat)
  | _, .input data => putBytes line i data
  | _, .fileOffset file offset => putBytes line i (file.toBytes ++ offset.toBytes)
  | _, _ => pure ()

/-- What the call wrote for argument `i`. `done` is its result, if it succeeded. -/
private def unpack (line : Line) (call : Sysno) (done : Option Nat) (interrupted : Bool)
    (i : Nat) : Param → Arg → BaseIO (Option (List Byte))
  | .inout _, .input old | .fdSet _, .input old => getBytes line i old.length
  | .pollfds _, .input old => do
    return ((← getBytes line i old.length).zipIdx.filter (6 ≤ ·.2 % 8)).map (·.1)
  | .outPartial _, .output size =>
    let slept := call matches .nanosleep | .clock_nanosleep && !interrupted
    getBytes line i (if slept || (call == .wait4 && done.getD 0 == 0) then 0 else size)
  | .outCounted _ item, .output size | .outOrCount _ item, .output size =>
    getBytes line i (min size (done.getD 0 * item))
  | .outSizedBy length, .output size => do
    let full := Bits.ofBytes 32 (← getBytes line length 4)
    getBytes line i (if done.isSome then min size full.toNat else 0)
  | .outPartialSized _, .output size => do
    let control := u64At (← getBytes line 8 8) 0
    let used := if call == .recvmsg then control.toNat else size
    getBytes line i <| done.elim 0 fun n =>
      if call matches .recvfrom | .prctl then min n size else used
  | .outShaped .., .output _ | .outReceived _, .output _ => getBytes line i (done.getD 0)
  | .outIovec count, .output size | .outIovecPartial count, .output size =>
    getBytes line count (min size (done.getD 0))
  | _, .output size => getBytes line i (if done.isSome then size else 0)
  | _, _ => pure none

/-- Lowers a count to what the rooms hold. A long transfer becomes a short one. -/
private def lowerCount (words : Array UInt64) : Param × Arg → Array UInt64
  | (_, .value _) | (_, .fault) => words
  | (.iovcnt pairs, .input data) => words.set! (pairs + 1) (data.length / 8).toUInt64
  | (.inCounted count, _) | (.inSized count, _) | (.inout (.nodes count), _) | (.fdSet count, _)
  | (.outReceived count, _) | (.outPartialSized count, _) | (.inArray (.nodes count), _)
  | (.outShaped count _, _) =>
    words.modify count (min room.toUInt64)
  | (.outCounted count item, _) | (.outOrCount count item, _)
  | (.inArray (.items count item), _) =>
    words.modify count (min (room / item).toUInt64)
  | (.pollfds count, _) => words.modify count (min (room / 8).toUInt64)
  | _ => words

/-! The requests of `confine.h` and `maps.h` reuse the numbers of calls that are not passed to the
host. -/

private abbrev FETCH := Sysno.fork
private abbrev CHOOSE := Sysno.arch_prctl
private abbrev LIST := Sysno.rt_sigreturn
private abbrev SHOW := Sysno.vfork
private abbrev REAP := Sysno.rt_sigaction
private abbrev NAME := Sysno.mmap
private abbrev GROW := Sysno.brk
private abbrev READ := Sysno.mremap
private abbrev LET_GO := Sysno.munmap
private abbrev KEEP := Sysno.pause
private abbrev PLACE := Sysno.mprotect
private abbrev STORE := Sysno.madvise
private abbrev PUNCH := Sysno.mlock
private abbrev REPORT := Sysno.mincore

/-- The requests above that the guest waits for, and `clone` and `futex`. -/
private def ownSignatures : List Signature :=
  [.lockless NAME .wide [], .lockless READ (.infallible .wide) [.long, .outCounted 2 1],
   .lockless LET_GO (.infallible .wide) [.inStruct 0], .lockless SHOW .small [.inSized 1],
   .lockless .clone .wide [.long, .optional (.outEvenOnError 4)], .lockless PUNCH .zero [],
   .lockless .futex .small
     [.inStruct 16, .int, .int, .perhaps (.inStruct 16), .perhaps (.inStruct 16), .int]]

/-- The model passes on `madvise` only to make a hole in a mapped file. Files are read for a mapping
in small parts, to save memory. Such requests go to `mapsLine`, the last line. -/
private def onHost (line mapsLine : Line) : Request → Line × Sysno × List Arg
  | .syscall .madvise args _ => (mapsLine, PUNCH, args)
  | .syscall call args _ => (line, call, args)
  | .openMapping size prot flags fd offset =>
    (mapsLine, NAME, [(~~~line).toBitVec, size, prot, flags, fd, offset].map .value)
  | .readMapping _ _ left =>
    let size := min left (2 ^ 20)
    (mapsLine, READ, [.value (~~~line).toBitVec, .output size, .value (.ofNat 64 size)])
  | .releaseMappings numbers =>
    let bytes := numbers.flatMap (Bits.ofNat 64 · |>.toBytes)
    (mapsLine, LET_GO, [.input bytes, .value (.ofNat 64 numbers.length)])
  | .execve .. | .openSegment .. | .syncAtExit | .abandon | .threadId | .changed .. =>
    (mapsLine, LET_GO, [.input [], .value 0])
  | .timeout realtime absolute time =>
    let flag := fun b => Arg.value (.ofBool 64 b)
    (line, .clock_nanosleep, [flag !realtime, flag absolute, .input time, .value 0])

/-- The call may skip bytes of a buffer, as `getdents64` does between entries. -/
private def skips (call : Signature) : Bool :=
  call.call matches .getdents | .getdents64 || call.params.any (· matches .outPartial _)

/-- A call the host has been asked to make. -/
structure Pending where
  line : Line
  number : Sysno
  args : List (Param × Arg)
  /-- A result to give without making the call. -/
  forced : Option U64
  /-- Outputs that are known already. -/
  knownOutputs : List (List Byte) := []
  /-- As `Result.cutErrors` gives them. -/
  interrupts : Option (List Errno) := none
  admits : U64 → Bool := fun _ => true

def Pending.canBeCut (p : Pending) : Bool :=
  p.interrupts.elim (p.admits (negErrno EINTR)) (!·.isEmpty)

/-- The errors with which the confinement turns calls down. -/
def refusals : List Errno := [EPERM, EACCES, EMFILE, ENOSYS, EOPNOTSUPP]

/-- Makes a call on an idle line, if a row covers it and the runner has its form. `q` has the shape
`perform` gives it. `old` is what its rooms hold, the last first. Returns when every call under way
has ended or is blocked. -/
def submit (line : Line) (q : Request) (rows := Signature.external) (forced : Option U64 := none)
    (old : Unit → List (List Byte) := fun _ => []) : BaseIO (Option Pending) := do
  let (line, number, given) := onHost line ((← newChild) - 1) q
  if (given.drop 8).contains (.value noMessages) || given.getD 11 (.value 0) != .value 0 then
    return none
  let number := ([(Sysno.sendmmsg, .sendmsg), (.recvmmsg, .recvmsg)].lookup number).getD number
  if number == .futex_waitv then return none
  let words ← given.mapIdxM fun i arg =>
    match arg with
    | .value v => pure v
    | .fault => pure 1
    | _ => (·.toBitVec) <$> roomAddress line i.toUInt64
  let some call := (ownSignatures ++ rows).find? (·.accepts number (words ++ [0])) | return none
  let args := (call.params.map (·.core)).zip given
  for (use, arg) in args, i in [:10] do pack line i use arg
  if skips call then
    for (_, i) in given.zipIdx.reverse.filter (·.1 matches .output _), bytes in old () do
      putBytes line i bytes
  -- A sleep that is cut before it begins has all its time left.
  if number matches .nanosleep | .clock_nanosleep then
    putBytes line (given.length - 1) (given.flatMap (·.contents))
  if let (.outPartialSized _, .output _) := args.getD 6 (.int, .value 0) then
    putBytes line 6 ((old ()).getD 2 [])
  if args.any fun x =>
      x matches (_, .fault) && !x matches (.inCounted _, _) | (.outReceived _, _) then
    let refused := call.refusals words given
    let errno :=
      if refused.any (·.1 == EINVAL) && !refused.any (·.1 == EFAULT) then EINVAL else EFAULT
    return some { line, number, args, forced := negErrno errno }
  if let .returns _ (.opened k) _ := call.fds then
    let flags := if let some (.input how) := given[k]? then u64At how 0 else words.getD k 0
    unless [O_RDONLY, O_WRONLY, O_RDWR, O_PATH].contains (accessOf flags) do return none
  let stores := [FUTEX_WAKE_OP, FUTEX_LOCK_PI, FUTEX_UNLOCK_PI, FUTEX_TRYLOCK_PI, FUTEX_LOCK_PI2]
  if number == .futex && stores.contains (argNat words 1 % FUTEX_PRIVATE_FLAG.toNat) then
    return none
  if forced.any (call.result.allows words ·) then return some { line, number, args, forced }
  let mut w := args.foldl lowerCount (words.map UInt64.ofBitVec).toArray
  if [.sendmsg, .recvmsg].contains number then
    w ← putHeader line (number == .recvmsg) w
  post line number.number.toUInt64 (w.getD 0 0) (w.getD 1 0) (w.getD 2 0) (w.getD 3 0) (w.getD 4 0)
    (w.getD 5 0)
  let admits := call.result.allows words
  let interrupts := call.result.cutErrors
  return some { line, number, args, forced := none, interrupts, admits }

def signal (number : Nat) : Option Nat := if number == 0 then none else number

/-- Sets of descriptors are written only as far as the table reaches, where `count` bits are set. -/
private def trimSets (args : List (Param × Arg)) (count : Nat) (outputs : List (List Byte)) :
    List (List Byte) :=
  let sets := args.countP (· matches (.fdSet _, .input _))
  let trim := fun size => (outputs.take sets).map (·.take size)
  let sizes := (List.range 24).reverse.map (8 * 2 ^ ·)
  (sizes.find? fun size => ((trim size).flatMap Answered.members).length == count).elim outputs
    (trim · ++ outputs.drop sets)

/-- With no child there are zeros around a gap, also if the call was cut before it began, and no use
of resources. -/
private def waitidOutputs (failed : Bool) (outputs : List (List Byte)) : List (List Byte) :=
  let missed := failed || outputs.any fun x => x.length == 28 && x.head? == some 0
  let zeros := fun (x : List Byte) => x.mapIdx fun k b => if k / 4 == 3 then b else 0
  if missed then outputs.map fun x => if x.length == 28 then zeros x else [] else outputs

/-- Waits up to `micros` microseconds for the reply. Once it has come the line is idle. -/
def Pending.wait (p : Pending) (micros : UInt32) : BaseIO (Option SyscallReply) := do
  unless ← pure p.forced.isSome <||> answered p.line micros do return none
  let found ← p.forced.getDM ((·.toBitVec) <$> result p.line)
  let inside := (p.interrupts.bind (·.head?)).filter fun _ =>
    [EINTR, ERESTARTSYS].contains (errnoOf found)
  let word := inside.elim found negErrno
  if p.number == .recvmsg && p.forced.isNone then splitHeader p.line
  let done := if isErrno word then none else some word.toNat
  let interrupted := [EINTR, ERESTART_RESTARTBLOCK].contains (errnoOf word)
  let outputs ← p.args.zipIdx.filterMapM fun ((use, arg), i) =>
    unpack p.line p.number done interrupted i use arg
  let outputs := trimSets p.args word.toNat outputs
  let number ← if p.forced.isSome then pure 0 else raised p.line
  let outputs := outputs.map (if p.forced.isSome then [] else ·)
  let outputs := if p.number == .waitid then waitidOutputs done.isNone outputs else outputs
  return some ⟨word, p.knownOutputs ++ outputs, signal number.toNat⟩

/-! ## Programs, by the requests of `confine.h` -/

private def aboutPath (line : Line) (call : Sysno) (path : List Byte) (offset := 0) :
    ExceptT U64 BaseIO ByteArray := do
  putBytes line 0 (path ++ [0])
  post line call.number.toUInt64 (← roomAddress line 0) (← roomAddress line 1) room.toUInt64
    offset.toUInt64 0 0
  let size ← result line
  if isErrno size.toBitVec then throw size.toBitVec else get line 1 size

/-- A file that may be run. -/
partial def readExecutable (line : Line) (path : List Byte) (data := ByteArray.empty) :
    ExceptT U64 BaseIO ByteArray := do
  let more ← aboutPath line FETCH path data.size
  if more.isEmpty then pure data else readExecutable line path (data ++ more)

def selectExecutable (line : Line) (path : List Byte) : ExceptT U64 BaseIO Unit :=
  Functor.discard (aboutPath line CHOOSE path)

/-- The personality turns ASLR off and keeps the usual layout. -/
def fixedLayout (line : Line) : BaseIO Bool := do
  post line Sysno.personality.number.toUInt64 0xFFFFFFFF 0 0 0 0 0
  let personality ← result line
  return personality < 2 ^ 32 &&
    personality.toNat &&& (ADDR_NO_RANDOMIZE + ADDR_COMPAT_LAYOUT) == ADDR_NO_RANDOMIZE

/-- The descriptors that a new program would keep, in four bytes each. -/
def descriptors (line : Line) : ExceptT U64 BaseIO ByteArray := do
  post line LIST.number.toUInt64 (← roomAddress line 0) (room / 4).toUInt64 0 0 0 0
  let count ← result line
  if isErrno count.toBitVec then throw count.toBitVec else get line 0 (4 * count)

/-- Ends all calls, closes all descriptors but these, which are in order, and goes over to the
program that was chosen on the line. -/
def exec (line : Line) (kept : List Nat) : BaseIO Unit :=
  become line ⟨(kept.flatMap (Bits.ofNat 32 · |>.toBytes.map .ofBitVec)).toArray⟩

/-- A request to open a file with this text. -/
def openText (text : List Byte) (flags : Arg) : Request :=
  .syscall SHOW [.input text, .value (.ofNat 64 text.length), flags] false

/-- The action for SIGCHLD decides whether children wait to be collected. -/
def setSigchldAction (line : Line) (action : List Byte) : BaseIO Unit := do
  let word := fun offset => UInt64.ofBitVec (u64At action offset)
  post line REAP.number.toUInt64 (word 0) (word 8) 0 0 0 0
  Functor.discard (result line)

/-- A new thread gets the name of its creator. -/
def copyName (source target : Line) : BaseIO Unit := do
  for (line, command) in [(source, PR_GET_NAME), (target, PR_SET_NAME)] do
    post line Sysno.prctl.number.toUInt64 command.toUInt64 (← roomAddress source 0) 0 0 0 0
    Functor.discard (result line)

/-! ## Mapped files. Their bytes come as `put` in `maps.c` describes. -/

/-- More of the file of this mapping will be read on this line. -/
def growing (line : Line) (number : Nat) (offsetAndSize : ByteArray) : BaseIO Unit :=
  Functor.discard (maps GROW.number.toUInt64 (~~~line) number.toUInt64 offsetAndSize)

/-- The file that was read on this line is mapped under this number, or will not be. The result says
that the mapping can never be writable. -/
def mapped (line : Line) (number : Option Nat) : BaseIO Bool :=
  (!·.isEmpty) <$> maps PLACE.number.toUInt64 (~~~line) (number.elim (-1) (·.toUInt64)) .empty

/-- Only the mappings with these numbers are left. -/
def keepMappings (numbers : ByteArray) : BaseIO Unit :=
  Functor.discard (maps KEEP.number.toUInt64 (numbers.size / 8).toUInt64 0 numbers)

/-- Writes a page back, and gives the bytes that were new. -/
def writeBack (file : U64) (page : Nat) (bytes : ByteArray) : BaseIO ByteArray :=
  maps STORE.number.toUInt64 (.ofBitVec file) (page * pageBytes).toUInt64 bytes

/-- Some of the changes that the guest has not seen. -/
def changes : BaseIO ByteArray := maps REPORT.number.toUInt64 0 0 .empty

end X86.User.Outside
