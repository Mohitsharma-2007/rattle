# The record of attack: AnTT's, and the public record of other systems

`overview.md` has the summary; this page has the rows.
It was first counted on 2026-11-24. Nearly all rows were found by AI agents that attacked or read the code, on made-up text.
A *wrong yes* is a text that AnTT accepted and should have refused, or that meant another term than it reads.
Faults cured before 2026-11-02 were not all kept, so the counts are lower bounds.
Paths are under `docs/` and `crates/`; dates are of 2026.
The figures on Rattle come from an earlier, unpublished version of it.
**"The kernel" on this page is the old one** (not published), which gave the verdicts until December; section 1a has the main one (`kernels/judge`), which the rows call new, and the proved one (`kernels/proved`).
The reference checker is not published.
Rows that name `rw`, `simp`, `grw`, `search`, `omega`, `cc`, `grind`, `grind_qf` and `first_of` were drawn on those tactics as they stood until Dec 15. They have been replaced since. The rows' texts were run again on the new ones: five open rows are shut by that, and no cured row on limits, axioms or seals is back; the others are left as they stood. Known of the new tactics, with no row and not counted: where a goal or a premise asks for data, `grind` and `grind_qf` above all, and calls that go through them, can take a value or an instance that nothing forces, or another value past a count, in part with no note. It shows where others read the term: in a statement, an `abbrev`, or a body that an `unfolding` line opens.

Kinds: **F** a false statement was admitted as checked; **S** the item was well typed, but stale or not what the text meant; **N** a rule was not enforced, and nothing false followed; **Q** a query gave a wrong answer, and nothing was admitted.

`overview.md` sorts the rows by what a user loses: **F**; **N**, with the kernels' K1, K3, K4 and J1; and **S** in three parts: a tactic's choice (rows C50, C51, C52, C54, C56, C60, C62, E24, E34, E39, E42, E53, E54, E55, E66, E67, E70, E71, E72, E77, E79, E81, E83, E86, E87, E91, E93, E94, E96, E97, E100, E101, E104, E106, E107, E110, E114, E115, E117, E122, E123, E125, E126, E127, E129, E132, E133, E134, E135, E136, E137, E138, E152, E154, E161, E162, E163, E164, E165, E166, E175, E187, E202, E218, E224, R6, R7, R13, R14, R18, R21, R22, R23, R24, R27, R28, R29, R30, R31, R32, R33, R34, R35, E229, E230, E231, R38, R39, R41, R44, R46, E233, R47, R49, E236, R50, R52, R53, R55, E238, E239, E240, E241, E242, E243, E244, R56, R57, E245, R61, R62, E250, E251, R63, E254, E255, E256, R64, R67, R70, R71, E257, E258, R74, R76, R81, E263, R85, R86, R87, R93, R94, R95, R98, R104, R105, R106, R107, R108, R112, R113, R123, R124, R125, R132, R135, R139, E301), the cache's other rows, and the rest.
A row is **F** if a run of `antt check`, or of a host that uses the interface as its pages say, accepted ⊥ or a statement that is false as that run reads it, or left unlisted an axiom that the text rests on or passes on. (A yes over stale files to a text that today's sources make false is **S**. So is a text that every run misreads alike, and that gives ⊥ only through an allowed axiom: E280 counts once, as **F**, for that class; E273, E274 and E291 were counted before that rule, and stay **F**.) Rows go by cause. Not counted: what a trusted extension computes (N1 to N3), what is left of N4 (steps that are built under two lists of a host's extensions), an axiom whose text means something else after an edit below it, by the rules as they are specified, and, as open, the mixes of files that `--interfaces` alone, or a host's unlinked steps, take on trust. By this rule seven are known to be open:

- C116, a class, by the command too: what AnTT fills in, in or beneath an allowed axiom's statement (a tactic's term, an instance, an implicit argument, the constant of an `unfold … in`), goes by the order of unfolding and by limits, which can differ from run to run, and by spelling. Faces that stand, among others: the value that `grind` takes at data, which can turn on a count, above all in a definition that an `unfolding` line opens (⊥ was drawn so by the command, at the default limits, in some ten made-up shapes, most with no note); the lemmas that `simp` applies under another step limit; the entry that `first_of` takes, where another clause leaves an argument blank, or where the elaborator drops a limit that the kernel met (two such places are known); interfaces against sources (past the link, with nothing stale), the size of a comparison beside an `unfold … in`; for hosts, lent files and libraries in another order. Shut since they were drawn: names that clash in a hash (R127), a chain of some 4,000 imports, a term nested so deep that a first reading runs out of stack, and a limit of the kernel's that a tactic's look-up of an instance passed over in silence. A made twin of the key of the tactics' memo (R135) would be a face; none was drawn.
- C93, by the command too: a changed axiom passes the link, by steps that were not run again (for instance after an edit that no step has read, after a project file changed or a file was added or removed, below a module whose file is gone or can't be read, where a look at a text fails, or over a folder that stands in for another), or by a host's doing (its own resolver, a save during the check); and ⊥ passes with no axiom where `check_with` or `Entry::open` is given a folder whose step is running. ⊥ also passes where the steps of two working copies overlap at one output folder, or where a link to a step's folder is turned to another build and back during the check. A step's output is named by the last 32 bytes of its sum, so a host's longer sums that end alike let any mix pass. By the command it passes so if an interface or a record was being overwritten in place while a run read it.
- E280, a class, by the command, from source, and for hosts: where AnTT reads a name, an operator, a fixity or an import otherwise than its rules say, the text can give ⊥ if it stands in or beneath an allowed axiom's statement. Each open row in which a text means another term may be a member; most members found since Dec 15 have no row of their own, and are not counted. ⊥ has been drawn from these, which stand: E273 (listed apart), E280 itself (where an operator is hidden or refused at a place, the text is not refused, but read by another operator, as a plain name, at the refused one's level, or, in a face, by the built-in connective), E172, E190, E269, R101, R111, R131. Shut since: E274, R138, E302, R89, E291, E307. A text that follows the rules, and only looks like another statement, is no fault and no member: check what a statement means by `antt type` or `antt info`, and for an audit by `antt print --standalone`.
- E273, for hosts: where another library's line that led to a plug-in tactic's own set is turned, a call in a host's term goes on with no set, so an allowed axiom over it can read otherwise.
- C104, for hosts, and by the command in a check of a folder below a library's root: a stale facade, or a text that only passes a name or a module on, lists no axiom; each text that uses the name lists it. A check of `src` or of a file does not list the axioms of a dependency's module that is passed on whole and that no text uses.
- C117, for hosts: an axiom over a plug-in's fall-back reads otherwise from run to run, where a cycle of paths, or one that the text lacks, is cut elsewhere.

By layer and month:

| where | Sep | Oct | Nov | a false statement checked | last found | met by users | open |
|---|---|---|---|---|---|---|---|
| **the kernel's admissions, from text** | **3** | **0** | **1** | **1**: 32-bit counters that wrap, shown only with narrowed counters | **Nov 27** | 0 | 0 |
| the new kernel's | | | 5 in Dec | **4**: closed proofs of ⊥ | Dec 14 | 0 | 0 |
| reading of text | 4 | 1 | 5 | 0, but one read as a proof of false | Nov 27 | 0 | 1 host's text that reads otherwise |
| the cache | 0 | 14 | 53, and 61 in Dec | **21**: a root whose look fails, old parts that could not be moved away, a file that passes for another by a literal, a made collision of a checksum, seven mixes of checked files from two states of the sources or two roads, a race of threads over a warm cache, two stale lists of a facade's axioms, two extensions of a host over one folder (N4), two ways in which an axiom reads otherwise in another run, a Rust host in a race with a rebuild, a host's session that only prints, two runs of `antt check` in a race over one cache folder, and a kept folder whose lower modules were checked apart (in a run that fails on a refusal further down, or a host's build over parts) | Dec 16 | 1, as terms that differ and convert | **4 false statements** (above); a stale yes that is left of the host's race (its first check, raced by its own tooling); 2 plug-ins that break their contract; 20 stale or other answers than a fresh check's; 1 class with no known case; 1 rule not asked of a host's later module |
| the elaborator | 10 | 10 | 141, and 145 in Dec | **4**: a mount that was served another folder, a name that fell back on a field, two ways in which an operator is read as another, one of which stands for a class | Dec 24 | 3 in audits, 1 in everyday use | **3 false statements** (above); 68 texts that read otherwise; 51 harmless |
| the new elaborator's own | | | 139 in Dec | **1**: an axiom that reads two ways | Dec 15 | 0 | 74 texts that read otherwise; 1 stale; 27 harmless |

## 1. The kernel's admissions, from text

| # | found | the kernel accepted | fixed |
|---|---|---|---|
| K1 | Sep 28 | ill-sorted text under a face that can't hold (14 of 29 texts, "nearly all … kernel bugs"); nothing false | Sep 28 |
| K2 | Sep 29 | **`boom : Empty`**: 32-bit counters wrap. Shown with a narrowed counter; full width needs `--step-limit 4e10`, ~215 GB (never run); found after a like fault in the reference checker | Sep 29 |
| K3 | Sep 29-30 | a `let` that binds a proof variable; "nothing false … in about 200 texts"; found by the reference checker | Oct 15 |
| K4 | Nov 27 | a written `tcoe` whose line only computes to a data type: transitivity, stability and canonicity fail there, and the kernel panics; no false statement was drawn from it; the reference checker breaks too | Dec 3 |


Two more faults broke a law and showed as a wrong no: untyped conversion (Sep 1) and `hcom` at records (Sep 21).
K2 at full width wants `--step-limit 4e10` and about 215 GB, and was never run.
Row E10 below is kernel code too, fooled while it served the elaborator; no admission is known to have leaned on it.
The daily attacks found none of the first three.
Not counted: text under a face that cannot hold, which the kernel does not type, by design; changes of design with no case, such as lines as forms (Oct 1); two known faults, which are argued and have no case.
A search for more, in the design history, the history of the theory and the refused fixtures' comments, found none; K4 came on Nov 27, from a new reading of the code.

## 1a. The new kernel, and the proved one

It has given the verdicts of `antt check` since December. Five wrong yeses of it have stood on the trunk: three for under three hours each, and two for three days or more, which some 80 hours of our own attacks, summed, did not draw.
The proved kernel rechecks finished files in `antt-core`. The old kernel decides nothing any more; it rechecks our libraries every night.

| # | found | the kernel accepted | kind | fixed |
|---|---|---|---|---|
| J1 | Dec 11 | what a remembered call came to where a sealed constant unfolds was used where it does not, so an abstract definition equaled its body | N | Dec 11 |
| J2 | Dec 11 | **a closed proof of ⊥**, also from ordinary source: what a remembered call came to kept a variable of a context that was gone, and a later variable of another type was taken for it | F | Dec 11 |
| J3 | Dec 11 | **a closed proof of ⊥**: a head form was carried over a substitution that changes it | F | Dec 11 |
| J4 | Dec 14 | **a closed proof of ⊥**, also from ordinary source, at a memory limit of 16 GiB or more for a task: a place in the lists of the compiler to bytecode was cut to 32 bits (run on a file of 98 KB at 24 GiB) | F | Dec 14 |
| J5 | Dec 14 | **a closed proof of ⊥**, also from ordinary source, at the default limits, given much memory (51 GiB from source, 20 GiB by a host's ordinary calls, or a crafted file of over 4 GB): the loader's count of operands was cut to 32 bits | F | Dec 14 |

| | |
|---|---|
| how it was written | in hours, from the rule pages, the source of the reference checker and of `antt-native`, three pages on the old kernel's devices for cost, a one-page design, and half of the suite below; it keeps the old kernel's trait for extensions and its kinds of error |
| a rival | another kernel was written from the same pages, with a compiled machine and a collector; it is not in this folder, and serves as a second judge in our tests. Eight wrong yeses were drawn from it |
| a second judge | the old kernel, whose rules and strategy it shares, and it was tested against the old kernel's verdicts while it was written; not the reference checker |
| real items | all of `lib`, the ports, Rattle's logic, a model of a processor, seven ports of Lean libraries (250,000) and two large proofs by reflection with their libraries (470,000 and more), and parts of Rattle's crates: all accepted, as by the old kernel |
| questions | 1.4 million with the old kernel's verdicts, half of them not in view while it was written: 2,287 fixtures and probes, mutants, 394,000 instances of the laws, 27,000 from texts of past attacks, and sets aimed at its devices; then 5.1 million random ones, 240,000 random programs, and 96,316 made-up texts checked from source (203 declarations newly pass and 3 newly stop, all at limits); then some 50 million random questions more, judged by their generators or by two other kernels, with each difference put to the old one: no wrong verdict (six jobs were dropped unread) |
| what the suite sees, before the compiler to bytecode | 1,537 of 1,553 faults planted in the old kernel that can move a verdict; in the new one 4,710 of 7,081 (1,021 of the 1,121 planted by hand); of the rest 579 are caught by texts written since (218 gave a wrong yes), some 1,770 are argued harmless, and about 160 are open (these groups overlap) |
| found in its drafts, past the suite | twelve wrong yeses: a name that was taken, decided by the order of threads; a huge power cut to zero; two lists out of step after a limit; a closure over the wrong frame; a missing body counted as an axiom; a stale head form; five in the compiler to bytecode, which was added last; and, in a later device, a seal whose stated type was not typed (by a host's calls); all mended or dropped. Three more devices for speed let ⊥ be proved in their drafts (one from core text, two by a host's calls), and were dropped. Some 120 other finds: a limit, no answer or much memory where the old kernel answers, two crashes, a deadlock, two races; some 60 kinds are open, all of cost; in one, a limit turns on the order of threads |
| its `unsafe` file | a race detector on 18 sets and a build that checks each raw access on 62: clean; Miri found one data race, mended, and passes the file's tests under both aliasing models; the gate holds that record |
| its newest rule | η at an empty type, added to both kernels and to the reference checker on one evening; hours of attack |
| not done | a proof; a reading by a person; months of use |

The proved kernel (`kernel/proved.md` has the theorem, its limits and what it trusts). No false statement is known to pass it within the theorem's premises.

| | |
|---|---|
| how it was written | from the new kernel's code and the rule pages; so it is no independent judge where its theorem is silent: exact levels, sealing, annotations |
| the proof, checked by us | translated again from the Rust, byte for byte the same; built with Lean 4.33.1; three standard axioms; replayed by Lean's own rechecker; two planted faults caught |
| the statement, read by us | two audits of an earlier version, before η at an empty type (one saw no translation, one read no proof), found no input within its premises that proves ⊥. They found what it leaves out: items on trust or under an axiom, a live `antt check`, one statement from bytes to verdict (since added), a proof that a real run meets the premises (an unproved census tests them) |
| real items | `lib`, the ports, all of Mathlib as translated terms, and, by an earlier version, Rattle's folder and compiler (130 million items, counted for each unit of the build, over 703 axioms and what other units judged): all accepted |
| questions | the new kernel's 1.4 million, with mutants of levels, seals, annotations and records among them: no other verdict, 8 unanswered. Of 9,109 accepted texts of past attacks it refuses none, and meets a limit on 3 |
| its `unsafe` code | Miri passes the store and small sessions under both aliasing models; a build whose heaps move at each reset gave no crash and no other verdict on 36 sets and five libraries at up to 16 threads (run only by the code's writer) |
| where it parted from the rules | an earlier version accepted an extension type whose last clause is `⊥ ↦ []` (nothing false followed), and refused two kinds of right text; and its filter of the grammar gave up after a count, so an edited file with an ill-formed term passed (nothing false followed); all mended. A count that wrapped let a crafted file skip the class check of its variables (a file of 4 GiB; nothing false followed), mended. Open: a forged file can keep it running past its limits; and a made twin of a 64-bit hash makes it refuse a true text |
| not done | a proof of our own rules; a model under `lem` or `ac`; a reading by a person; months of use |

## 1b. The new elaborator

Its core (`crates/antt-refiner`, over `crates/antt-values`) and the tactics (`crates/antt-tactics`) replaced the old ones in December. The compiler of matches, the session, the cache, messages and prints stayed; the look-up of names was written anew later. The rows E below were found in the old code; a row stays "open" unless its text was run under the new one and the fault was gone.

| | |
|---|---|
| how it was written | the core in a day, from the specification and the tests; the tactics as a port |
| what rests on it | which term a text means; nothing that the kernel decides. Its evaluator is a copy of the new kernel's, with one file of `unsafe`, on which Miri ran small tests and found one fault of borrowing |
| against the old one | item by item, by conversion: no type, declaration or readable body differs in `lib`, the ports, Rattle's logic and `core`, a model of a processor and seven ports of Lean libraries (4.5 million types), and in 264 of Rattle's crates (36 million items); the old kernel passes its files of twelve projects; the reference checker refuses none of 101,767 items of `lib` and the ports and 142,220 of Rattle's logic (1,328 unanswered, and 9,733 rest on those) |
| texts of past attacks | 94,552, with 3.1 million declarations: some 17,000 newly pass and 6,000 are newly refused, three fifths of the refusals since a call no longer goes past a blank that is open; of the terms that moved some 40,000 convert, some 840 don't, each through a tactic's call, and some 500 were not judged |
| cured faults | of the 101 cured wrong yeses outside the cache that have a written description, 94 were written out again and hold; 7 need a host |
| open faults | of the 60 wrong yeses that were open before these attacks began, 33 stand, 6 stand in a kin's form, 9 are gone, and 12 could not be run |
| found in its drafts | in some twenty waves of attack, and by reading, causes in the new one alone: no false statement; some 190 texts that meant another term, 30 stale answers, 115 rules not held, 170 panics; most are mended. Drafts of later changes gave as many wrong yeses again, none false |
| proofs lost and won | half of the lemmas of `lib`, the ports and seven ports of Lean libraries, each restated and proved by a tactic from the lemma itself: the old `grind` proves 16,210, the new one loses 58 and wins 1,704; `rw` (8,413), `simp` (8,402) and `search` (25,206) lose none |
| a separate attack | some 380 false texts, 240 tries at hiding an assumption and 200 edits over a warm cache: nothing false passed, and no answer was stale |
| not done | a reading by a person; a second program for what a text means; months of use |

These were found in the new elaborator alone, on made-up text, and reached the trunk:

| # | found | what passes | kind | fixed |
|---|---|---|---|---|
| R1 | Dec 11 | the constant of an `unfold … in` takes an idle variable, under `∨` and by a dozen more roads, so it is another term than its twin's | S | open (listed) |
| R2 | Dec 11 | a recursive call's forced blank is read as one field in one copy of a clause and as another in the next | S | Dec 11 |
| R3 | Dec 11 | in the catch-all of a bare `elim`, or in a binder group, one text has two readings | S | open (listed) |
| R4 | Dec 11 | the readings of a call in a type are compared only where the goal is plainly data | S | open (listed) |
| R5 | Dec 11 | in a type under `∨` a check that waits is taken up in each branch | S | open (listed) |
| R6 | Dec 11 | a call that may not choose yet is passed over where its goal is no plain data type | S | open (listed) |
| R7 | Dec 11 | a `let` whose value waits is read as a no, so a plug-in takes another entry | S | Dec 11 |
| R8 | Dec 11 | the subject of an `elim` with no motive passes into an argument | N | open (listed) |
| R9 | Dec 11 | ill-typed text in an entry that is dropped is left unread, by four roads | N | open (listed): narrowed on Dec 11 |
| R10 | Dec 11 | an instance is filled with no look-up | N | open (listed) |
| R11 | Dec 11 | in a sketch a hole is spared or met late, or hides a level past its bound | N | open (listed) |
| R12 | Dec 11 | what a host passes to a module's name is dropped where a `let` stands round it | S | Dec 11 |
| R13 | Dec 11 | a plug-in's tactic is handed no hypothesis once 64 are in reach | S | open (listed) |
| R14 | Dec 11 | `simp L at h` has its last word past an entry with an outer blank, and states another type | S | open (listed) |
| R15 | Dec 11 | a library gives one verdict by its folder and another by its interface | S | open (listed) |
| R16 | Dec 11 | a trial that is kept loses the elaborator's own refusal, so a plug-in's or-else goes past it | N | open (listed) |
| R17 | Dec 11 | a written blank or a typed pattern in an entry is dropped, unchecked, with its `let`, its λ or a pattern's named argument | N | open (listed): narrowed on Dec 11 |
| R18 | Dec 11 | the order of last words goes by places, so a host's tree has two verdicts or two terms by the order of its texts | S | open (listed) |
| R19 | Dec 11 | a host's `where` function under its parent's name means the parent | N | Dec 11 |
| R20 | Dec 11 | a binder group whose call waits for an older blank is read once, so the use of one name decides the other's type | S | Dec 11 |
| R21 | Dec 11 | a constructor under a `let` in the list of `search` or `simp` is not applied, so another rule is taken | S | Dec 11 |
| R22 | Dec 11 | an entry whose blank is solved by an open `let` is passed over, so `hlevel` takes another | S | open (listed) |
| R23 | Dec 11 | `simp` in an entry says yes past an open hypothesis, and that decides a `first_of` at data | S | open (listed) |
| R24 | Dec 11 | `first_of` goes past an ambiguous instance under `grw` | S | Dec 11 |
| R25 | Dec 11 | a host's dimension node over a term variable passes at the head of an application | N | Dec 11 |
| R26 | Dec 11 | a recursive call whose blank hangs on a block's parameter passes where the clause names that column | N | open (listed) |
| R27 | Dec 11 | a call that breaks off in the list of a call that is not made is passed over, so `first_of` takes another entry | S | open (listed) |
| R28 | Dec 11 | `search` keeps a stale no, and at data gives another term | S | Dec 11 |
| R29 | Dec 11 | the witness that `grind` finds moves with a match in the clause | S | Dec 16: gone with the old tactics |
| R30 | Dec 11 | `rw` takes a plain fit before a written one that fits late | S | Dec 11 |
| R31 | Dec 11 | an entry's omitted record that is known by one field is split before `rw` matches, so another instance is rewritten | S | Dec 11 |
| R32 | Dec 11 | the open part of a listed call's split record is matched as a plain argument, and is solved unforced | S | open (listed): narrowed on Dec 11 |
| R33 | Dec 11 | a call that has waited is checked in the task's copy alone, meets a limit there, and `first_of` takes another entry | S | Dec 11 |
| R34 | Dec 11 | `rw L at h` fills the argument of a `where` function from the hypothesis before the list, and gives another value | S | Dec 11 |
| R35 | Dec 11 | in its block a constructor that is short of fields, listed by its whole path, is passed over for another entry | S | open (listed) |
| R36 | Dec 11 | a written blank under an entry's λ is solved by η, so `rw` takes a bare instance first | N | open (listed) |
| R37 | Dec 11 | a blank whose spine repeats a projection only after a long computation is solved, unforced | S | Dec 11 |
| R38 | Dec 11 | `rw` goes by an entry's head to tell whether the list fills its blanks first, so an idle `let` moves the place that it rewrites | S | open (listed) |
| R39 | Dec 11 | a later `simp` speaks before the call whose last term tells a hypothesis, and solves another value | S | open (listed) |
| R40 | Dec 11 | a recursive call in an entry that is dropped is forgotten while it holds a blank, so the eliminator differs from its written twin's | S | Dec 11 |
| R41 | Dec 11 | a named argument is matched to the last place of that name, so `rw` rewrites another place | S | open (listed): narrowed on Dec 11 |
| R42 | Dec 11 | a premise that speaks of its own variable alone is followed from any goal in a look-up | N | Dec 13: the look-up's rule allows it, and it ends |
| R43 | Dec 11 | at a subtype of a path type a look-up follows a candidate whose premise is under way | N | Dec 12 |
| R44 | Dec 11 | `grind` computes a closed product before it looks for a key, so another lemma gives the witness | S | Dec 16: gone with the old tactics |
| R45 | Dec 11 | in `rw L at h` an implicit record is solved whole from one field, unforced | S | open (listed) |
| R46 | Dec 11 | `rw` under a binder passes over an instance that names the variable in a dead case alone | S | open (listed) |
| R47 | Dec 11 | the value that `grind` gives turns on the name of a bound dimension | S | Dec 11 |
| R48 | Dec 11 | a written bound of `search` that equals the default is not kept in its second course | N | open (listed) |
| R49 | Dec 11 | under a binder `rw` computes a call first, so it takes a place that names the variable as written | S | open (listed) |
| R50 | Dec 11 | a solved blank is spelled by the first of two functions that are written alike, so `simp` fires another lemma, or the item lists an axiom that its text never names | S | open (listed) |
| R51 | Dec 11 | a blank that stands under another blank alone is solved by an opened call, so a lemma finds no call | S | open (listed) |
| R52 | Dec 11 | behind a typed `let` or a wrapper `rw` fills an entry's arguments in the order of the side that it found | S | open (listed) |
| R53 | Dec 11 | the memory of the search that rewrites goes by bound names, so a value turns on them | S | open (listed) |
| R54 | Dec 11 | a blank at a plain pattern is solved by the call to which its side has stepped, so a lemma finds no call | S | open (listed) |
| R55 | Dec 11 | `rw L at h` passes over the recursion that a fired clause left, and rewrites a later place; a shape that real text can write | S | open (listed) |
| R56 | Dec 11 | a blank that a synthesized constructor states in an entry leaves the call, so later text picks it | S | open (listed) |
| R57 | Dec 11 | the recursion that a fired clause leaves is read back as bare cases, so a later `rw` or `simp` takes another place or lemma; a shape that real text can write | S | open (listed) |
| R58 | Dec 11 | a `let` outside an `unfold … in` is computed under the form's line, so the constant takes fewer variables | N | open (listed) |
| R59 | Dec 11 | a function that is forced as an argument is read as its body, so another module's private name enters a public statement | N | open (listed) |
| R60 | Dec 11 | a recursive call's blank that is forced to a pattern with an unnamed implicit field is generalized further, so the eliminator differs from its written twin's | S | open (listed) |
| R61 | Dec 11 | what `cc` finds for a recursive call's blank in a trial reading of the clause is handed on, so the eliminator or a row's value differs from its written twin's | S | open (listed) |
| R62 | Dec 11 | in a copy of a catch-all the calls of a `first_of` no longer share what they compute, so a later call answers | S | open (listed) |
| R63 | Dec 11 | a plug-in that sees all is handed induction hypotheses with no type, and takes another term | S | open (listed) |
| R64 | Dec 11 | `grind` tries a lemma's later premise past its no and marks it as tried, so an idle lemma moves the witness | S | Dec 16: gone with the old tactics |
| R65 | Dec 11 | a look-up's answer goes by the order of two look-ups in one body | S | Dec 12 |
| R66 | Dec 11 | a blank that shows only under an element of an empty type is solved by that element's spelling, unforced | S | open (listed): narrowed on Dec 13 to an entry of a tactic's list |
| R67 | Dec 11 | a tactic fills an entry's blank that η at an empty type leaves free, so another term comes out | S | open (listed) |
| R68 | Dec 11 | two instances that differ only under elements of an empty type both fit, so a look-up, or a call, takes the other one | S | open (listed) |
| R69 | Dec 11 | a recursive call's left-out proof of a negation is read as the pattern's, so the eliminator differs from its written twin's | S | open (listed) |
| R70 | Dec 11 | η at an empty type stays on in a plug-in's task after a call of `assumption` or `hlevel` that refuses, so the plug-in takes another term | S | open (listed) |
| R71 | Dec 11 | in a record of over 64 parts a call at a path speaks later than in a short one, so a text passes whose short twin is refused | S | open (fix) |
| R72 | Dec 11 | what a term ranges over, or the name that is made for it, turns on its size, in three shapes | S | open (listed) |
| R73 | Dec 11 | past the size at which the table of values forgets, an idle `let` gives a blank another solution | S | open (fix) |
| R74 | Dec 11 | the matcher keeps a no and serves it where more is known, so `rw l at h` passes over the first place | S | open (fix) |
| R75 | Dec 11 | from 13 dimensions deep a face is put into a value that does not name it, so a found term is spelled otherwise | N | open (listed) |
| R76 | Dec 11 | whether the matcher's late reading is asked turns on the place that was walked last, so `grw` passes over the first place | S | open (listed) |
| R77 | Dec 11 | a tactic that a host refuses by name is reached through another tactic | N | Dec 12: a stated limit of the option |
| R78 | Dec 11 | a look-up takes a candidate whose type goes on behind an `abbrev`, and refuses it written out | N | open (listed) |
| R79 | Dec 12 | where two goals of a look-up are alike but lead otherwise, what has run before decides between a fit and a refusal | N | open (listed) |
| R80 | Dec 12 | in corners a proof that an `unfold … in` opens in a public field shows as its constant, or under a private mark | N | open (listed): narrowed on Dec 12 |
| R81 | Dec 12 | in the matcher's second reading a noted variable is dropped where its type can't be written without another, so `rw` refuses or takes another place | S | open (listed) |
| R82 | Dec 12 | fresh dimensions wrap at a fixed number, so a look-up's condition reads two nested lines as one | N | Dec 12 |
| R83 | Dec 12 | a host's import line with an empty list drops its path and levels unread | N | Dec 12 |
| R84 | Dec 12 | a `pub` set of instances brings a member that its module doesn't export, also into a client's `pub` signature | N | open (listed) |
| R85 | Dec 12 | a set of instances that is itself refused is passed over inside `first_of`, which answers by another entry | S | open (listed) |
| R86 | Dec 12 | what the matcher answers at a place turns on what earlier walks have left, so one entry's walk moves the instance that the next entry of `rw` takes | S | open (listed) |
| R87 | Dec 12 | past a million steps the matcher's clock, which an earlier entry starts, decides the instance that a later entry of `rw` takes | S | open (listed) |
| R88 | Dec 12 | a path has two meanings in one file, by the place: beside a named block of its first name, or past a second applied line under one name | S | open (listed): narrowed on Dec 12 |
| R89 | Dec 12 | an operator's chain reads by another fixity in a named block than below it, where the header or a section shares the name | S | Dec 22: narrowed on Dec 12 to a `mutual` block, where a fixity line for an operator that a line brought is dropped in silence; such a line is now refused |
| R90 | Dec 12 | a host that lends a named block lends its whole file | N | open (listed) |
| R91 | Dec 12 | in a named block a glob is read after the lines below it, and a plain line fixes the levels of a header's name anew | N | Dec 12 |
| R92 | Dec 12 | in a named block a section's line that brings a constructor is not held against the block's later names, so the name has two meanings | S | open (listed) |
| R93 | Dec 12 | `grind` counts a match by the length of its binding, so at some 64 variables a try ends sooner and another lemma gives the value | S | Dec 16: gone with the old tactics |
| R94 | Dec 12 | past four million steps a call that is made again drops what its row had computed, so another entry of `first_of` answers | S | open (listed) |
| R95 | Dec 12 | past 4,096 rounds of a tail recursion `rw` no longer sees the call at its end, and rewrites a later place | S | open (listed) |
| R96 | Dec 12 | the terms that a line gives to a named block are put for a sibling block's parameter in a set's member, so a tactic takes another term | S | Dec 12 |
| R97 | Dec 12 | after a refusal in a block's first opening the second reads the header with later instances in scope | N | open (listed) |
| R98 | Dec 12 | in the last attempt of `search` a value at data may come from an instance that is looked up, past a listed term | S | open (listed) |
| R99 | Dec 12 | in named blocks three small rules are not held: one name for a module, the end of a line's right to unfold, and a built-in sign above the block's own operator | N | open (listed) |
| R100 | Dec 12 | a look-up is refused alone and passes after another that has computed its part, in two shapes | N | open (listed): narrowed on Dec 12 |
| R101 | Dec 12 | a line that goes through a type's name brings another constructor than the term means, or passes above the line that brings the type | S | open (listed) |
| R102 | Dec 12 | a `pub` signature with two `unfold … in`, the second's type naming the first, shows a private name | N | open (listed) |
| R103 | Dec 12 | an instance that is passed on at given arguments loses them when a host lends it to a snippet, so another value is admitted | S | open (listed): narrowed on Dec 12 |
| R104 | Dec 12 | where the stage of `simp` in the cases is cut at its count, a later attempt leaves another goal, so a value at data turns on the count | S | open (listed) |
| R105 | Dec 12 | the course of `grind` that runs as `grind_qf` gives a value at data that differs from its twin's at a variable relation | S | open (listed): also in everyday shape, where it makes up a field of the goal that nothing tells, an error or a result, alone or as an early entry of `first_of`; a note tells that this course gave the term |
| R106 | Dec 12 | a plug-in that hands its call on to `grind` gets fewer hypotheses once 64 names are in reach, so a value turns on idle ones | S | open (listed) |
| R107 | Dec 12 | joins of levels that a walk leaves behind are counted for each copy, so the matcher passes over a place by a count | S | open (listed) |
| R108 | Dec 12 | a plug-in's tactic that checks a text before it looks up an instance gets one over a variable with no type, and takes another course | S | open (listed) |
| R109 | Dec 12 | `antt fmt` reads a block's lines as the header's, so an alias that is spelled like the library changes a term | S | Dec 12 |
| R110 | Dec 12 | behind applied names a glob drops a module's names in silence, so the prelude's are meant | S | Dec 12 |
| R111 | Dec 12 | a glob's row that is spelled like the library covers the first name of a line below the header | S | open (listed) |
| R112 | Dec 12 | the last attempt of `search` may guess a composition at a sealed type that hides data, so the guess picks a value | S | open (listed) |
| R113 | Dec 12 | `rw` looks up no class at a place whose type has one element, so it passes over that place, and rewrites a later one | S | open (listed) |
| R114 | Dec 13 | a blank is solved by a path at a dimension that the path ignores, so a constant takes an idle dimension; and through a `coe` a statement still goes by what has run | S | open (listed) |
| R115 | Dec 13 | behind an applied name a child's line that gives one level is dropped, so a module is taken at another level | S | Dec 13 |
| R116 | Dec 13 | `antt fmt` takes a path's first name for the file's definition where a child has that name too, so it reads another fixity and changes a term | S | Dec 13 |
| R117 | Dec 13 | instances that a line below the header brings are tried in the written order, so of two fits that convert the order of lines picks one, with its axioms | N | open (listed): narrowed on Dec 13 to one instance that two lines give other terms, and to a file's own blocks |
| R118 | Dec 13 | `rw (law a) at h` takes the first of two instances that differ in a level alone, with no note | N | open (listed) |
| R119 | Dec 13 | a blank whose laws are filled last stays a record in a case of a local match, so it is spelled otherwise than its written twin, and may show a private law | N | open (listed) |
| R120 | Dec 13 | where a split blank has two laws, one told by the text and one open, the whole is written as the term that its data names, so the told law is dropped for one that converts | S | open (listed) |
| R121 | Dec 13 | whether a blank is split at a record, or a composition steps, goes by what has run, so an idle line moves a value | S | open (listed) |
| R122 | Dec 13 | a look-up puts an instance with the terms of an applied line into a `pub` signature, though these name something private | N | open (listed) |
| R123 | Dec 13 | in the further run of a refused `rw` or `simp` a count, such as eight late places, can decide which place is taken | S | Dec 13: that run was taken back |
| R124 | Dec 13 | past 100,000 steps a closing `simp` leaves instance arguments out, so the proof may be another one, and rest on another axiom, where the goal hides data | S | open (listed) |
| R125 | Dec 13 | the further run remakes the whole list, so `rw (e₁, e₂) t` may take another place than `rw e₁ (rw e₂ t)` | S | Dec 13: that run was taken back |
| R126 | Dec 13 | past a bound on fruitless work a blank takes the spelling of a later stuck type, so through a tactic a value moves | S | open (listed) |
| R127 | Dec 13 | two names of modules that were chosen to share a hash give two definitions one rank, so the order of admission decides which unfolds first, and a tactic's call beneath an allowed axiom makes it state ⊥ in some runs from source | F | Dec 13: such a clash stops the check |
| R128 | Dec 13 | a proof that two calls drop takes the first argument that was noted beside it, so through a tactic a value goes by the order of arguments or of `let`s | S | open (listed) |
| R129 | Dec 13 | at a family whose index is a coercion over a path field, a compiled case names the outer variable for its own, so a clause means another term | S | open (fix) |
| R130 | Dec 13 | past a share of steps a blank takes another spelling, which matches, derived definitions and the rule for fields read as text, so an eliminator or a type turns on a count | S | open (listed) |
| R131 | Dec 13 | behind an applied name a library that is mounted there gets nothing from the line, so its instance is looked up anew, and the type is another | S | open (listed) |
| R132 | Dec 14 | in the last try of `search` with its goal written out, a count at the default depth can choose the value at data | S | open (listed): also at a path in a type with loops, or in a universe, with no count and no note |
| R133 | Dec 14 | a look-up counts a candidate as apart by a premise with no fit, which the goal may yet name, or names in a more general text, so a text and its instance take different instances | S | open (listed) |
| R134 | Dec 14 | the start of a list in the syntax tree is cut to 32 bits, so in a group of some 300 GB a constructor reads an earlier list, and a statement means another term (shown only with narrowed counters) | S | Dec 14 |
| R135 | Dec 14 | the memo of tactics' calls goes by a hash that two chosen numerals can share, so a second call at data takes the first one's term on one road and not on another | S | open (fix) |
| R136 | Dec 15 | a costly comparison is put off, so the rule that a case of `elim v` may not name `v` is not enforced, and the unmatched value is admitted | N | open (listed) |
| R137 | Dec 15 | for a host, a plug-in's call that waits for its goal goes on as if it stood outside a type, so a module counts as accepted beside a hole in an alternative that was dropped; the admitted term has none | N | open (listed) |
| R138 | Dec 15 | an operator that an `open` finds through another record's `*` takes the fixity of another line, so a false equation of every ring passes as written | S | Dec 15 |
| R139 | Dec 15 | under more than 64 variables `rw` does not see that a blank is still open, so its choice decides a value outside its call | S | open (listed) |

## 2. The other layers

### The kernel through its Rust API

| # | found | what was accepted | kind | fixed / open |
|---|---|---|---|---|
| A1 | Sep 24 | two sessions' prepared items mixed: `absurd`, marks clean (found by a user of the kernel's API) | F | Sep 24 |
| A2 | Sep 24 | another arena's mark cuts a prepared item: `absurd` | F | Sep 24 |
| A3 | Sep 24 | an abandoned item is admitted later: two definitions, one name | N | Sep 24 and 28 |
| A4 | Sep 24 | prepared items listed out of order: ⊥ in a release build, marks clean | F | Sep 24 |
| A5 | Sep 24 | two stores' cores swapped: two types called equal | Q | Sep 24 |
| A6 | Sep 24 on | bare handles of another session, and since Dec 3 scratch handles of another thread, read as own: well typed as printed | S | open (as designed) |
| A7 | Sep 29 | ill-sorted text in a dead position, from Rust | N | Sep 29 |
| A8 | by Sep 24 | a handle kept across `discard_to` names another term | S | Sep 30 |
| A9 | Oct 2 | the trust door skips a declaration's universe; a later item at `Type 4000000000` | N | Oct 4 |
| A10 | Oct 2 on | public queries fooled, eight ways run; `infer` types a closed term as `Empty`; the admitting call refused each that was followed up | Q | open (listed) |
| A11 | Oct 2 | value handles kept past a collection: two wrong yeses | Q | Oct 22, collector deleted |
| A12 | Oct 25 | after a caught panic an id goes to another item ("a mislabel, not a wrong yes" as listed; counted here) | S | Oct 26 |
| A13 | Dec 11 | a caller's own judge behind a session admits any body, marks clean | F | Dec 11 |

### Native extensions

| # | found | what was accepted | kind | fixed / open |
|---|---|---|---|---|
| N1 | Oct 26 | an operation bound to a definition not written for it: closed ⊥; the trust report names it | F | open (listed) |
| N2 | Oct 27, in its draft; on the trunk since Oct 29 | the same door: an honest extension bound to a stricter declaration | F | open (same door; not listed) |
| N3 | Dec 11 | a host's own extension under one of AnTT's names is bound to the new kernel's operations by number, and read in its encoding | F | open (listed): narrowed on Dec 11 |
| N4 | Dec 12 | two extensions of a host's own ship one module, and a cached read of it counts as the build's, so ⊥ passes over a warm cache | F | Dec 13 (left: parts don't state the list of extensions, so a private name can pass, and ⊥ under an allowed axiom, linked too; two copies that differ in their Rust alone are trusted alike, and pass ⊥ over one folder) |

Not counted: 3.38, laws fail under an extension that breaks its duty (Nov 11; a stated limit).
The audit of Sep 29 found nothing here.

### Reading of text

| # | found | what was accepted | kind | fixed / open |
|---|---|---|---|---|
| T1 | Sep 28 | invisible characters: `Empty`+U+1D173 declared as `Bool` reads as a proof of `Empty`, report clean | S | Sep 29 |
| T2 | Sep 28 | core text: what stands before the first declaration unread; comments and white space unchecked | S | Sep 29 |
| T3 | Sep 29 | core reader drops text after a quoted name such as `"{-"`, and accepts (found by comparison with the reference checker) | S | Sep 29 |
| T3b | by Sep 30 | core text can name the kernel's four own definitions for the Kan rules (found the same way; `fixtures/reject/core/AKanRulesOwnDefinitionCannotBeMeant.core.antt`) | N | Sep 30 |
| T4 | by Oct 15 | `{-` swallows honest text; a look-alike hides a comment's end | S | left as designed, Oct 22 |
| T5 | Nov 8 | digits with a leading zero at labels and projections | N | Nov 8 |
| T6 | Nov 13 | layout: a block swallows the next lines | S | Nov 14 |
| T7 | Nov 27 | a postfix operator keeps its associativity beside an infix one with the same first part | N | Nov 27 |
| T8 | Nov 27 | the path of an empty group in a `use` line isn't read | N | Dec 8 |
| T9 | Nov 27 | a tab before the first line of a host's term counts one column, and a `do` block is read otherwise | S | open (listed): narrowed on Nov 28 |

Not counted: a fault of the formatter (it gave another program; cured Nov 13); the Agda converter's silent defects (Sep 23-24): tools, not the checker; rules of core text's names changed on Nov 7.

### The cache and its records, with honest files

| # | found | what was accepted | kind | fixed / open |
|---|---|---|---|---|
| C1-3 | Oct 4-8 | a key, a hash, a read left out (3); one admitted a statement that the edited file makes false | S | by Oct 9 |
| C5 | by Oct 21 | verdict by which modules the run imported | S | Oct 21 |
| C6 | Oct 30 | `use M.{R.f}` unrecorded; a `refl` theorem outlived its statement | S | Oct 30 |
| C7-8 | Oct 31 | a constructor's type; an `open` line's field (2) | S | Oct 31 |
| C9-12 | Oct 31 | roads that only a plug-in takes (3 + 1) | S | Oct 31 |
| C13-14 | Nov 3 | whole paths: privacy and `deps` unrecorded (2), closed in three hours | N | Nov 3 |
| C15 | Nov 5 | a stale part taken; 17 hours on the trunk; no landed host could reach it (found with Rattle) | S | Nov 5 |
| C16 | Nov 7 | two builds, one key, two proofs | S | Nov 7 |
| C17 | Nov 12 | a record without a stopped run's reads; read, never drawn | S | Nov 13 |
| C18 | Nov 14 | two checks at once record a refused module as accepted | S | Nov 14 |
| C19-20 | Nov 15 | parts lose a privacy refusal (2) | N | Nov 15 |
| C21 | Nov 16 | two steps at once mix their parts | S | Nov 16 |
| C22 | Nov 17 | a root stands over another valid file; the joint attack missed it | S | Nov 17 |
| C23 | Nov 17 | a failing `use` line unseen | S | Nov 18 |
| C24 | Nov 18 | unreadable entry dropped; a debug switch in no key; read | S | Nov 18 |
| C25 | Nov 18 | a mix of two states refused once, then accepted | S | Nov 18 |
| C26 | Nov 19 | a yes after a run at a lower step limit | N | Nov 19 |
| C27 | Nov 22 | cached under one limit, read under a higher: five texts | N | Nov 22 |
| C28 | Oct 4 on | the class: no known instance; tested, not proved | - | open (fix) |
| C29 | Oct | a plug-in's identity and mark are trusted | S | open (as designed): it breaks the contract, and plug-ins are trusted |
| C30 | Oct 31 | a plug-in goes by untracked data | S | open (as designed): it breaks the contract, and plug-ins are trusted |
| C31 | Nov 25 | a child that a host gives or takes away leaves the parent's file standing, also across the steps of a build | S | Nov 25 |
| C32 | Nov 25 | in a build in steps, a plug-in's look-up that a part answers "absent" isn't asked again above | S | Nov 26 |
| C33 | Nov 26 | cached under a small limit on memory, read under a larger one: a stop that nobody was told of | S | Nov 26 |
| C34 | Nov 26 | in a build in steps, a path through a private or mounted child that shares a definition's name is read as that definition's field | S | Nov 26 |
| C35 | Nov 26 | in a build in steps, a name below `open f use *` is read as a field where one check reads a module that no step carried | S | Nov 26 |
| C36 | Nov 26 | after an edit: what the kernel read to refuse a tactic's first proof is in no list of reads, though a second run is admitted | S | Nov 26 |
| C37 | Nov 26 | in a build in steps, a lower folder made anew from the same texts with another body leaves the file above standing; drawn with a plug-in that answers otherwise under one identity | S | Nov 26 |
| C38 | Nov 27 | in a build in steps, a plug-in goes on through a module's row to a part that shows no names, and its miss stands | S | Nov 27 |
| C39 | Nov 27 | a root stands by one record over an import that stands by another, which speaks of another file of the same text; drawn with a plug-in that answers otherwise under one identity | S | Nov 27 |
| C40 | Nov 27 | in a build in steps, a plug-in drops the refusal of a path to a module that no step carried, and builds another term than one check does | S | Nov 27 |
| C41 | Nov 27 | a visited module that ends with no file isn't held to its line, and the roots above stand; drawn with a plug-in that answers otherwise under one identity | S | Nov 27 |
| C42 | Nov 27 | after an edit: a plug-in dropped the refusal of a path into a stopped module, or a name was read as a field there, and the file holds when that module is mended | S | Nov 27 |
| C43 | Nov 27 | a plug-in dropped the refusal of a path into a native extension that was off, and its file holds when the extension is on | S | Nov 27 |
| C44 | Nov 27 | a plug-in dropped the refusal of its own term at a small stack's limit, and its file holds under the usual stack | S | Nov 27 |
| C45 | Nov 27 | after an edit: a pasted blank in a block's header becomes `_`, and the block's records are installed | S | Nov 27 |
| C46 | Nov 27 | a race: the lower steps' sum is taken at the start, their parts later; a stale yes can last, and the raced run itself accepted a closed false statement, on a lemma taken from the cache | F | open (listed): narrowed on Nov 27; and on Nov 29, after which the roads to false are those under C93; left: a stale yes after a raced first check, or a stale line on privacy, also by the command after a switch of branches during a check over interfaces |
| C47 | Nov 27 | after an edit: a note in a dropped try spent steps on reads that aren't kept; a stale yes at a count | N | Nov 27 |
| C48 | Nov 27 | a race between threads, with a cache or without: a clause over a pattern `abbrev` is admitted where two instances fit | N | Nov 27 |
| C49 | Nov 27 | a race: a module is made private while a host's check runs, and its user stands for good | N | Nov 27 |
| C50 | Nov 27 | after an edit: `search` finds another value over records than in a fresh check, since it compares nodes that items share or not | S | Nov 28 |
| C51 | Nov 27 | after an edit: a call's task numbers an eliminator's cases by their nodes, so `search` finds another value over records | S | Nov 28 |
| C52 | Nov 27 | after an edit: the members of a `mutual` block share nodes in a fresh check and not from records, so `search` finds another value | S | Nov 28 |
| C53 | Nov 27 | over parts a host's stated import of a private module is admitted | N | Nov 28 |
| C54 | Nov 27 | after a mount moves: a dropped refusal's print steers a count, and the file isn't held to the path; a stale yes at a count, or another term under a ceiling | S | Nov 29 |
| C55 | Nov 27 | over parts a mount that meets a child of which no part tells isn't refused | N | open (listed): narrowed on Dec 13 to a child of which no interface has a part |
| C56 | Nov 27 | an option that folds prints isn't in the checked file, and steers a count: a stale yes, or another term at a call's ceiling | S | Nov 29 |
| C57 | Nov 27 | a plug-in's look-up of an export finds it if a child was loaded and not if it was made, so another statement stands over the cache | S | Nov 28 |
| C58 | Nov 27 | a host drops a plug-in's refusal to lex a term, and the file stands after the exporter's table has moved | S | Nov 28 |
| C59 | Nov 28 | over parts, a part whose read fails counts as `pub`, so a private module can be named, and that lasts | N | Nov 28 |
| C60 | Nov 28 | the `where` helpers of a definition share a node in a fresh check alone, so `search` finds another value over the cache | S | Nov 28 |
| C61 | Nov 28 | over parts, a step that can't read a parent's text for a moment carries its private child as public | N | Nov 28 |
| C62 | Nov 28 | conversion's short cut goes by nodes, so a `search` with a ceiling of steps takes another term over the cache, and a lemma on it passes that a fresh check refuses | S | Nov 28: the roads from text; the root stays, with no wrong yes drawn |
| C63 | Nov 28 | a host's session that only prints fills a module anew, lets its old file stand without comparing, and takes the files above on trust; if the fill differs, `bad : Empty` is admitted there, and refused by the next check | F | Nov 28 |
| C64 | Nov 28 | a plug-in's refused try leaves a dead node that gives a definition another term; after an edit the cache accepts what a fresh check refuses | S | Nov 28 |
| C65 | Nov 28 | a module kept from the cache stands over a lower one whose file went or was rewritten during the run and that, checked again, came out otherwise, so a false statement passes, lastingly | F | Nov 28 |
| C66 | Nov 28 | after lower modules were checked by themselves over the same folder, one that is made again with another term goes unseen two steps up: a false statement is admitted above a kept stop at a step limit, or under `--allow-holes` above a refused lemma, in a run that fails; over a part, with a test's lever, a host's build accepts it | F | Nov 28 |
| C67 | Nov 29 | parts of one module that two lower steps made under two step limits are joined under the first limit, so a check above takes a term of the other, and accepts what one check over all refuses | S | Nov 29 |
| C68 | Nov 29 | over parts a module's definitions unfold in another order, so a call stops at the memory limit, a later run takes another lemma, and a step accepts a lemma about that term which one check over all refuses; it stays inside the step; listed since Nov 27 as a refusal | S | open (listed) |
| C69 | Dec 4 | over parts a plug-in dropped the refusal of a name taken at levels from a part that isn't shown, and its file holds when the part is shown | S | Dec 4 |
| C70 | Dec 4 | over a part that shows no names a module counted as taking no levels, for a plug-in that asks and for a line that it states, so a text passed which a check over the whole library refuses; on the trunk since that day | S | Dec 4 |
| C71 | Dec 6 | over parts a `pub` child with no part of its own (stopped by an error, a mount, or a lower step's module) counted as absent, so a plug-in dropped the refusal of a path into it and its other term passed, where a check from the texts answers otherwise; the rest of C42 | S | Dec 6 |
| C72 | Dec 9 | after a library gains, loses or changes a mount while another mount lies on the way to its modules, a path that a fresh check refuses, or reads as another library's, keeps its yes in the cache | S | Dec 9 |
| C73 | Dec 11 | a host's later module has its axioms held to the accepted list under the first module's name | N | Dec 11 |
| C74 | Dec 11 | a host's later module can take a name below an imported library, and see its private items | N | open (listed) |
| C75 | Dec 11 | what a plug-in is told of a promised item whose body is refused turns on the order of threads, and so do its module's items | S | Dec 13: a stated contract of the call |
| C76 | Dec 11 | the table of calls for read-back lists no read, so a respelled signature leaves a stale yes | S | Dec 11: gone with the old elaborator |
| C77 | Dec 11 | an edit below that brings a function's kept clauses leaves a stale yes | S | Dec 11 |
| C78 | Dec 11 | a file's key holds no places, though the places of a plug-in's nodes can decide a verdict: a stale yes | S | Dec 11 |
| C79 | Dec 11 | after an edit that refuses an item, a reader's steps move with no read: a stale yes at the step limit | S | Dec 11: gone with the old elaborator |
| C80 | Dec 11 | whether the new kernel makes its second run rests on the first run's reads, which a yes did not list: a stale yes where a fresh check meets a limit | S | Dec 11 |
| C81 | Dec 11 | a file's key holds its `mod` lines in 64 bits, so a `pub` that goes from a mounted module 64 deep leaves a stale yes | S | Dec 12 |
| C82 | Dec 11 | a host's resolver that states its mounts with no project gets one key for all mounts: a stale yes after a mount has moved | S | open (listed; breaks the contract): narrowed on Dec 12 |
| C83 | Dec 11 | a host's project with two libraries of one name is asked for the first one's mark: a stale yes after an edit of the second | S | Dec 12 |
| C84 | Dec 11 | in a host's editor session a name means another module with a cache than without | S | open (listed) |
| C85 | Dec 12 | the language server publishes no change when a lower step rewrites a mounted interface | S | open (listed): narrowed on Dec 12 |
| C86 | Dec 12 | where a host keeps no file for a module, each name read as absent there holds: a stale yes after an edit | S | Dec 12 |
| C87 | Dec 12 | through an interface over a mounted folder, a mark of `instance` or a ruleset's list that moves below is not seen: a stale yes | S | open (listed): narrowed on Dec 12 |
| C88 | Dec 12 | where a host gives a module's children, a new child under the name of a late line's alias is not seen: a stale yes | S | Dec 12 |
| C89 | Dec 12 | under `--recheck-links` a named block and a later module of its name each wrote one sealed body, so interface files of two states of the sources were linked as one build, and ⊥ was accepted | F | Dec 12 |
| C90 | Dec 12 | a name that has moved between a child module and a member of a type or named block has two owners in one session, while files checked before the move are in use, so ⊥ is accepted, under `--recheck-links` too; the old elaborator had it as well | F | Dec 12 |
| C91 | Dec 12 | the same root in a host's plain steps, with no interface and no block, also with empty caches: a lower step's output brings a text that is no longer declared | F | Dec 12 |
| C92 | Dec 12 | the same root in a plain check over a warm cache, for one run: the old file is left on disk, and a kept file reaches it through a broken module's leaf of syntax | F | Dec 12 |
| C93 | Dec 12 | a link holds an axiom by its name alone: a stale output rests on a false axiom that was once allowed, and today's private axiom of that name is allowed in its place, so ⊥ is accepted with empty caches; the old elaborator had it as well | F | open (listed): narrowed on Dec 13 to steps that were not run again, and to hosts: a module that is named like a built-in one, a resolver that departs from its project, a file that is saved during the check, a check that overlaps a step below it (there also with no axiom); the faces over what AnTT fills in are C116's |
| C94 | Dec 12 | where a child became a mount, an interface lists the name and leaves the mount out, so a stale part stands for it and a text means another item | S | open (listed): narrowed on Dec 13: `--recheck-links` refuses it, but for stale rows that come through a mount |
| C95 | Dec 12 | a stale interface's copy of a set stands beside today's item of that name, so a text over interfaces binds to the old one | S | Dec 13 |
| C96 | Dec 12 | over an interface a library may be mounted where the interface shows a child, which is refused over the folder | N | open (listed): narrowed on Dec 13 to a mount at the name of a shown type, row or block, or at the interface's own mount |
| C97 | Dec 12 | a race over a warm cache: an item that another thread has published and not yet noted is read as the build's own, so a kept file is never asked about it, and after an edit an axiom that nobody accepted passes, lastingly | F | Dec 12 |
| C98 | Dec 12 | under `--allow-holes`, over a stale interface or step, a row that is passed on binds by its name alone to the item of a new owner, so ⊥ is accepted, lastingly; the old elaborator had it as well | F | Dec 13 |
| C99 | Dec 12 | joined copies of a facade's part unite their imports, so a row binds to another owner's item | S | Dec 13 |
| C100 | Dec 12 | the levels on a leaf that a host's filled module states are not in its hash: a stale yes after they change | S | Dec 13 |
| C101 | Dec 12 | a step that reaches a module of its own by a path alone shows less from an empty cache than over a warm one, so the step above gets two verdicts | S | Dec 13 |
| C102 | Dec 12 | where two checks of a host share one folder, a part states the other run's native extensions and limits, so a check above takes native code's answer with none listed | S | Dec 13 |
| C103 | Dec 12 | where the copies of a parent's part can't be joined, a stale child still counts as `pub`, so a text means another item | S | Dec 13: `--recheck-links` refuses it |
| C104 | Dec 12 | in a host's steps the list of what a facade rests on leaves out what it passes on, so over a stale step, or beside another check in one folder, an axiom that nobody accepted passes unlisted; the old elaborator had it as well | F | open (listed): narrowed on Dec 13 to a stale facade, or a text that only passes its name on, as a root above a module that was made again; each text that uses the name lists the axiom |
| C105 | Dec 13 | a host's step that is run again under other limits, and refused, leaves an old file in its folder, which the check above takes for the step's: a stale yes | S | open (listed): narrowed on Dec 13: a file in a step's folder that the step did not write can still count as its own, and a step over a shown part has to be run again |
| C106 | Dec 13 | in a host's steps a warm check accepts where an empty cache stops, after a road or a limit has changed, in two shapes; a check from source accepts too | S | open (listed) |
| C107 | Dec 13 | two rows of one module share a name, one refused and one private, so over a warm cache a reader binds to the private one: in a run that stays refused, or, where a host's fill submits a name twice, with a yes | S | open (listed): narrowed on Dec 13 to a declaration's record, in a run that stays refused |
| C108 | Dec 13 | with holes allowed, an axiom that became a hole behind a part is still listed as the axiom over a warm cache | S | open (listed) |
| C109 | Dec 13 | over a warm cache, what a facade rests on is kept under the first sort of a `mutual` block, so when another sort leaves the block and takes up an axiom, a module that only passes its name on is accepted with the axiom unlisted, lastingly; the old elaborator had it as well | F | Dec 13 |
| C110 | Dec 13 | a step whose copies of a module differ leaves it out of its interface in silence, so a stale facade's copy stands alone for it under `--recheck-links` | S | Dec 13 |
| C111 | Dec 13 | an old child's interface, left below its parent's, is read by the check above and not by the parent's step, so the copies of the parent differ and the old child counts as `pub`: a text means the old item, and under `--interfaces` alone ⊥ is accepted (`--recheck-links` refuses it) | F | Dec 13: the parent's step is refused; a mix that is left wants `--interfaces` alone, which takes files on trust |
| C112 | Dec 13 | the fixity of an operator that an interface passes on is held to nothing, so after it changes below, a text above is read by the old one, linked too | S | open (listed) |
| C113 | Dec 13 | the main kernel meets its byte limit, begins again another way and says a plain yes, so the file serves a run under more memory that would stop at the step limit: a true statement passes warm alone | S | open (fix) |
| C114 | Dec 13 | over a stale step, the name that AnTT makes for an applied line is taken by another line of the same module, so a name that is passed on means a private item's application; the old elaborator had it as well | S | open (listed) |
| C115 | Dec 13 | where a host checks on two stack sizes over one cache, a limit that the reading ahead met is not always told, so a true statement passes warm that stops from an empty cache | S | Dec 13 |
| C116 | Dec 13 | a class: what AnTT fills in, in or beneath an allowed axiom's statement, goes by the order of unfolding, which can differ by the run's route, cache or limits, so ⊥ is accepted in one run and refused in another; its faces are listed at the head of this page | F | open (fix) |
| C117 | Dec 13 | where a host's plug-in, or a name under its flat names of modules, falls back on a refused path in an allowed axiom's statement, one run cuts a cycle of paths at another edge than another (warm, cold, or over a lent file), so the axiom reads otherwise, and ⊥ is accepted | F | open (listed) |
| C118 | Dec 13 | for a host with no project, a module whose starred field is named like a module that comes to use it stays accepted over a warm cache, where a cold check stops it | S | open (listed) |
| C119 | Dec 13 | a part that a step only carries stands for a module whose file is gone, so a linked check passes where the module's refused child and unaccepted axiom are seen by nobody | N | open (listed) |
| C120 | Dec 14 | the cache tells some states apart by 64-bit sums, which the author of two states of a text can make alike: two working copies that are checked at once over one cache folder, or a host that keeps its record over lower steps' files, load a file over another state of what it rests on, and ⊥ is accepted with no axiom; with holes allowed a hole drops from the list | F | Dec 14 |
| C121 | Dec 14 | a kept cache knows a file that it judged by two lines at their old places, so a second file that holds those lines in a string literal passes for the first: after an edit, a check of one file and the edit taken back, a stale term is loaded, and ⊥ is accepted with no axiom | F | Dec 14 |
| C122 | Dec 14 | a module's mark is the hash of its text or, under mounts, of a string that is made from that hash, so a text that is this very string keeps the module's old file over a warm cache | S | Dec 14 |
| C123 | Dec 14 | with holes allowed, the mark of what may rest on a hole goes by a place in a file's list of names, which can shift under equal text, so a hole drops from the list over a warm cache; a run without that flag refuses | S | Dec 14 |
| C125 | Dec 14 | for a host, where the old parts of a step's folder can't be moved away as a check begins, a new file lies beside them, and a check above accepts over the mix, lastingly; over a plug-in's fall-back an allowed axiom then reads otherwise, and ⊥ is accepted | F | Dec 24 |
| C126 | Dec 14 | the project file is read more than once in a run, so if it is replaced in between another library is checked, or written into an interface | S | open (fix) |
| C127 | Dec 14 | a module's file that comes after the folder was listed holds its `mod` line, and is never checked | S | open (fix) |
| C128 | Dec 15 | a class: a plug-in's tactic can learn of the session by public calls and fields that record no read (a native operation or literal, whether an item is an axiom, the instances, the clauses of a promised item), so a kept file stands where a fresh check refuses, and can rest on native code that nothing lists | S | open (listed) |
| C130 | Dec 16 | a root whose look fails drops out of a warm check, or of a step that writes an interface, or is reported without what it rests on, so ⊥ is accepted under an axiom that nobody accepted | F | Dec 16 |

Forged files are out of scope: they can pass a false reading of honest text.
Outputs of two states of the sources, mixed by a build, are left to the build.

### The elaborator

| # | found | what was accepted | kind | fixed / open |
|---|---|---|---|---|
| E1 | Sep 20 | a recursive call's change of a field dropped under an indexed match | S | Sep 20 |
| E2 | Sep 20 | came in at 08:16, reverted at 10:00 | S | Sep 20 |
| E3 | Sep 20 | two unwritten arguments swapped | S | Sep 20 |
| E4 | Sep 21 | a recursive call ill typed as written | S | Sep 21 |
| E4b-d | Sep 20-21 | text that reaches no kernel check, "the mild kind": two places in `where` helpers, a kept argument (3); kin of E9 | N | Sep 20 and 21 |
| E4e-g | Sep 20-21 | three more of that kind: a λ binder's annotation, a deriving clause's proof, a mutual sibling's call (3) | N | Sep 20 and 21 |
| E6 | Oct 1 | a `_` in a recursive call chosen, not forced | S | Oct 2 |
| E7 | Oct 1 | bare `elim` with `where` computes a wrong value | S | Oct 2 |
| E8 | Oct 7 | hostile text: a function that does not compute as its clauses say | S | Oct 9 and 15 |
| E9 | Oct 7 | ill-typed text read and dropped, six kinds of place | S | Oct 22-29; the rest stays as a limit |
| E10 | Oct 7 | kernel code, in the elaborator's task: conversion's second key answers a false question; admitted items well typed | S | texts Oct 9; key deleted Oct 22 |
| E11 | by Oct 15 | an import below a declaration; spellings that mean a like-named import | S | Oct 15 |
| E12 | Oct 15 | a declared name in its own declaration means the import | S | Oct 22 |
| E13 | Nov 13 | silent turns of a path's meaning (a known fault's cured point) | S | Nov 14 |
| E14 | Nov 14 | order of two `use` lines gives two terms (no harm mark, counted here) | S | Nov 14 |
| E15 | Nov 10 | A host's hole under a false face gives no goal where its text shares a place with earlier dead text | N | Nov 10 |
| E16 | Nov 8 | A module may hold `«data_types»` beside a child `data_types`: paths, the cache and prints go astray | S | Nov 12 |
| E17 | Nov 11 | A reader's file isn't warned where its path ends at a name that a type's member covers (found with Rattle) | S | Nov 12 |
| E18 | Nov 12 | The scope checker holds a plain spelling, `a_b`, against a marked one, `«a_b»`: some rules miss (found with Rattle) | S | Nov 13 |
| E19 | Nov 13 | A `use` line that begins with an alias is read again from the top, and can mean other than the term | S | Nov 14 |
| E20 | Nov 13 | Where `as` gives two constructors of a mutual block one name, the order of `use` lines moves a value | S | Nov 14 |
| E21 | Nov 13 | An axiom behind a name that a module only passes on by `pub use` isn't listed or refused there | S | Nov 15 |
| E22 | Nov 13 | An operator that a `×` binder binds isn't the one that the rest of the same sequence uses | S | Nov 13 |
| E23 | Nov 13 | A section of a `where` operator whose type begins with an implicit puts its open place there | S | Nov 13 |
| E24 | Nov 14 | The order of two `use` lines moves what `search` finds, where two constructors share a name | S | Nov 14 |
| E25 | Nov 17 | `my_n` and `«my_n»` are two names, so a binder `«my_n»` doesn't hide an import `my_n` (met by users, in an audit of Rattle's; a false clause was proved) | S | Nov 19 |
| E26 | Nov 17 | The port's `⊎` and `∨₁` stand level with `×`, so `A × B ⊎ C` is read as `A × (B ⊎ C)` | S | Nov 17 |
| E27 | Nov 17 | In a λ, `{n = z}` binds a variable spelled like a constructor, where a clause would match it | S | Nov 17 |
| E28 | Nov 18 | A later field can mention a numbered field before a dot, against the stated rule | N | Nov 24 |
| E29 | by Oct 30 | elim x is a fold, not a case split: uses of x by other names in cases compute unexpected values | S | open (as designed) |
| E30 | Nov 6 | A pattern's word can bind a variable where a constructor was meant; the warning misses some cases (found in Rattle's review; users met it on Nov 24, and a nested case on Nov 27) | S | open (as designed): it warns and admits; those cases are warned of since Nov 25 and 27, but a misspelled pattern abbreviation gets no warning inside a block or under the file's own `mod` line |
| E31 | Oct 26 | Implicit found only inside a term of a type like Unit passes the check but no use infers it | N | Dec 10: a signature need not determine its implicits |
| E32 | Oct 31 | Some recursive calls get the wrong verdict: a right sketch refused, wrong sketches accepted | N | open (listed) |
| E33 | Nov 6 | A signature is admitted whose implicit path has a face that holds everywhere, and no use infers it | N | Dec 10: a signature need not determine its implicits |
| E34 | Nov 10 | Under a `let`, and in a few more places, a written implicit can still change a tactic's proof (met by users, as a refusal) | S | open (listed): narrowed on Nov 28 |
| E35 | Nov 12 | An implicit under a head that a use supplies, `X (f n)`, counts as determined; at `f := k` it isn't | N | Dec 10: a signature need not determine its implicits |
| E36 | Nov 13 | A λ handed to a function or a tactic can bind an implicit position; two right sections are refused | S | open (as designed): implicits stand in declared signatures alone |
| E37 | Nov 13 | A name that the prelude brings is still passed over, in silence, for an operator with that part | S | open (listed) |
| E38 | Nov 14 | A prelude name above an `open` line that brings that spelling still means the prelude's, unsaid | S | Nov 25 for the prelude's names; found wider that day, and cured for any name |
| E39 | Nov 17 | `search` and `grind` choose a term at a goal that is data, so a statement can misread (met by users, in an audit of Rattle's) | S | open (listed) |
| E40 | Nov 17 | A name that a declaration binds elsewhere means an outer item of that name, with no word | S | open (listed) |
| E41 | Nov 18 | A longer operator that repeats its first part takes a chain from the shorter one, in silence | S | open (listed) |
| E42 | Nov 18 | In a few corners two readings of a tactic's call in a type can still give two terms | S | open (listed): one corner is left since Nov 25 |
| E43 | Nov 26 | the parameters of a block that holds only a `ruleset` are never elaborated, so a hole or ill-typed text there passes | N | Nov 27 |
| E44 | Nov 27 | inside a `module _` block a constructor hides a like-named one from above, so an ambiguous name is read as the nearer | N | Nov 27 |
| E45 | Nov 27 | in a host's term a path through a definition that shares a child's name is read as a field, where a file reads the child's item (met by users, in an audit of Rattle's; a clause that reads false was proved, on made-up text) | S | Nov 27 |
| E46 | Nov 27 | in a signature ill-typed text in a binder's annotation, in an argument that is dropped, passes unread beside a pattern that waits; on the trunk for 101 minutes | N | Nov 27 |
| E47 | Nov 27 | a recursive call is handed an outer hypothesis unchanged, and the function computes otherwise than a clause that the check passes over | S | Nov 27 |
| E48 | Nov 27 | a path through a renamed module is a mount's item or a field, by the route of its `use` line | S | Nov 28 |
| E49 | Nov 27 | under `rw … at h` an instance that isn't found is left to the types, and a value moves with an `unfolding` line | S | open (listed): narrowed on Nov 27, Nov 28 and Dec 11 |
| E50 | Nov 27 | a condition on a written level is dropped with a list entry that has blanks | N | Nov 27 |
| E51 | Nov 27 | in a catch-all a binder group's second name takes a call's term from another copy of the clause | S | Nov 27 |
| E52 | Nov 27 | `first_of` drops what the entries of a call owe, if it isn't made or finds nothing | N | open (listed): narrowed on Nov 27 and Dec 8 |
| E53 | Nov 27 | `rw` passes by a path's end under a binder, so two spellings state two types | S | Nov 28; two forms are left |
| E54 | Nov 27 | what `rw e at h` or `simp e at h` states can turn on an `unfolding` line | S | open (listed): narrowed on Dec 8 |
| E55 | Nov 27 | `rw` and `cc` guess a blank that stands outside their call | S | Dec 11: gone with the old elaborator |
| E56 | Nov 27 | the look-up of an instance enters a function type before it tries a candidate, so the value differs from that at a variable | S | Dec 11 |
| E57 | Nov 27 | a catch-all's later copy binds a λ's names at the wrong binders | S | Nov 27 |
| E58 | Nov 27 | an `elim y as …` in a `where` function matches on the variable of an earlier one | S | Nov 27 |
| E59 | Nov 27 | braces inside a type pass in a member of a `mutual` block | N | Nov 27 |
| E60 | Nov 27 | a recursive call takes level arguments that every other use refuses | N | Nov 28 |
| E61 | Nov 27 | an entry of `rw`'s list that fills an argument reaches the kernel as its value alone | N | Nov 27 |
| E62 | Nov 27 | under `unfold … in` the unused argument of a `where` function isn't checked | N | narrowed on Nov 27; the rest is counted under row E52 |
| E63 | Nov 27 | a tactic's entry with a blank loses what it hands to a `where` function that ignores it | N | Nov 28 |
| E64 | Nov 27 | `cc` takes a step by a listed entry inside a field that its proof drops, so no kernel sees the entry | N | Nov 28 |
| E65 | Nov 27 | in a host's tree a variable that binds twice makes a plain `let` count as an instance | S | Nov 28 |
| E66 | Nov 27 | `rw` and `simp` go on while a listed term's type is open, so a value differs from that of the form with the implicit written | S | open (listed): narrowed on Dec 11 |
| E67 | Nov 27 | a later run passes a tried call over by its place, so a value moves with the side of a face | S | Dec 8 |
| E68 | Nov 27 | a hole that a plug-in's tactic leaves unread has the declaration compiled as a sketch and admitted, so a clause's blank passes (found with Rattle) | N | Nov 28 |
| E69 | Nov 27 | in a host's term below a module, a name that it has both private and `pub` is read as the one or the other, by what else is named | S | open (listed): narrowed on Nov 28 |
| E70 | Nov 27 | a call inside a term that a plug-in's tactic tries can't wait, so the other term is taken, and a value moves with a written implicit (found with Rattle) | S | open (listed): narrowed on Nov 28 |
| E71 | Nov 27 | a signature with a tactic's call states another type if the body holds an `unfold … in` | S | Nov 27 |
| E72 | Nov 27 | beside an `unfold … in`, `search` orders terms by the numbers of solved blanks, so a value or a statement turns on written implicits | S | Dec 11: gone with the old elaborator |
| E73 | Nov 27 | after a case that is left open, a clause's blank passes that only another clause's face fills; on the trunk since that day, brought in by a change of ours, as argued | N | open (listed): narrowed on Nov 28 |
| E74 | Nov 28 | a rule set that a host builds may take a name in use, so `search` uses one member in a fresh check and another over the cache | S | Nov 28 |
| E75 | Nov 28 | under a block that a host builds, a whole path to an own item means it at the block's parameters, and not as from outside | S | Nov 28 |
| E76 | Nov 28 | under an assumed cofibration variable a blank is pruned though nothing forces it, so a text and its instance get terms that don't convert | S | Nov 28 |
| E77 | Nov 28 | a call that is made in place reads a comparison that waits outside it, and gives another path than with the implicit written | S | open (listed): narrowed on Nov 28 |
| E78 | Nov 28 | in a declaration's second run a look-up inverts an eliminator, and takes another instance than the written form | S | Nov 28 |
| E79 | Nov 28 | a hidden instance variable whose type is still open is passed over in a call | S | Dec 11: gone with the old elaborator |
| E80 | Nov 28 | a constructor that states its own type picks one of several, so a text and its instance are admitted at types that don't convert | S | Dec 13: the instance is refused, so the two no longer part |
| E81 | Nov 28 | a blank in an entry of `rw … at` is forced while a definition is shut and matched once it unfolds, so the statement moves with an `unfolding` line | S | open (listed) |
| E82 | Nov 28 | under native arithmetic that waits for a blank another blank is pruned unforced, so a text and its instance get terms that don't convert | S | Nov 28 |
| E83 | Nov 28 | a tactic in an author's term reaches hypotheses by the binders' own spellings, not the lent ones | S | open (listed) |
| E84 | Nov 28 | small rules of the text aren't asked of groups that a host builds: `unfold` of another module's axiom, a level name twice | N | open (listed): narrowed on Nov 28 |
| E85 | Nov 28 | `grw` hands out a term whose type isn't the goal, and under `unfold … in` a dropped call is admitted unproved | N | Nov 28 |
| E86 | Nov 28 | `grw` skips a left side that is still open, so a value moves with a written implicit | S | Dec 11: gone with the old elaborator |
| E87 | Nov 28 | `rw` rewrites by another entry where its call is made in place than where it has a task, and a written implicit can change the road | S | Dec 8 |
| E88 | Nov 28 | a tuple is a box at a composite type and a pair where that type has computed to a product, so a text and its instance can differ | S | open (ask) |
| E89 | Nov 28 | an implicit behind a face is inserted or not by whether the face holds, so a text and its instance differ | S | Nov 28 |
| E90 | Nov 28 | a false refusal for scope drops an instance that fits, so one of two is taken, and which one moves between spellings that convert | S | Nov 29 |
| E91 | Nov 28 | a call in place finds computed what the solving of a blank computed, so under `first_of` with a ceiling a value moves with whether the blank is written | S | Dec 11: gone with the old elaborator |
| E92 | Nov 28 | in a `mutual` block of one member, an argument that a `where` function ignores reaches no kernel; an over-large level passes | N | Nov 28 |
| E93 | Nov 28 | what `simp … at h` states turns on whether an implicit or a level in an entry's type is written or solved | S | open |
| E94 | Nov 28 | `rw` doesn't enter a call of a user's function that is named `rec_below`, so a statement turns on a name | S | Nov 28 |
| E95 | Nov 28 | a section hides the signature's instance argument from the look-up, and takes a global instance where its λ is refused | S | Nov 28 |
| E96 | Nov 28 | `rw (l, q)` also applies the equation that filled a premise, if its type writes a pair, a path or a unit out | S | open (listed): narrowed on Nov 28; `grw` is left |
| E97 | Nov 28 | the tactics' matcher holds two stuck `coe` or `hcom` together by node, so an inlined `let` moves what `simp … at h` states | S | Nov 28 (an applied `hcom` still fits by node; no value drawn) |
| E98 | Nov 28 | a section whose last open place stands before an implicit of the signature means another term than its λ | S | Nov 28 |
| E99 | Nov 28 | a path constructor written with one point at both ends gets two, if the point holds an `unfold … in` | S | Nov 28 |
| E100 | Nov 28 | `rw … at h` doesn't enter a call of a `where` function with nested patterns, so it states another type than at the top level | S | Nov 28 |
| E101 | Nov 28 | `simp` counts a law such as `f x y ≡ f x x` as a permutation, so the order of binders decides a verdict and a statement | S | open (listed) |
| E102 | Nov 28 | `simp` takes `←` on an entry that is no equation, where `rw` refuses it | N | Dec 1 |
| E103 | Nov 28 | beside `rw (f _ n)`, a recursive call's blank is filled with the pattern in a copy or on a face where nothing forces it, or where `rw` finds another value | S | Dec 5 |
| E104 | Nov 28 | `simp` asks "no step" of the place as written, so under a listed loop or automorphism a closed value moves with an abbreviation | S | open (listed) |
| E105 | Nov 28 | an `open` over a bare name looks its instance up again at each use, so a use can be the field of another value than the line opened | S | Nov 28: the instance; a refusal stays |
| E106 | Nov 28 | a value that `grind` or `grind_qf` finds at a sum moves with `--step-limit` alone | S | Nov 28 |
| E107 | Nov 28 | the value that `grind`, `grind_qf` or `search` chooses at a goal with several inhabitants moves with an `abbrev`, with η or with the place of binders | S | open (listed) |
| E108 | Nov 28 | an edit that `antt info` hands out brings an instance, which moves the statement of another declaration that has a hole | S | Nov 28 |
| E109 | Nov 28 | a `let` round a dimension or a cofibration, as an entry of a tactic's list, reaches no kernel; an over-large level passes | N | Nov 28 |
| E110 | Nov 28 | `simp` orders two `where` functions by their numbers as metavariables, so their order or an unused `let` moves a statement or a verdict | S | Nov 28 |
| E111 | Nov 28 | a blank in the header of a `module _` block is solved by each member apart, so one blank can have two solutions | N | open (listed) |
| E112 | Nov 28 | a constructor short of a field, with an implicit field behind it, is read in two ways by how much of its type is known, so a value moves with an inlined `let` | S | Dec 1 |
| E113 | Nov 28 | a `_` after a silent proof is taken for the proof, so a value moves when an `abbrev` is inlined | S | Dec 8 |
| E114 | Nov 28 | `simp` by `↔` doesn't enter the domain of a function type whose codomain names a `where` function, so it states another type than at the top level | S | Nov 29 |
| E115 | Nov 28 | `simp` and `rw` read a lemma about a `where` function otherwise than one about a top-level `abbrev` with the same clauses | S | open (listed): narrowed on Nov 28, 29 and Dec 1 |
| E116 | Nov 28 | an `elim` as the value of a record's field reads its scrutinee outside the field's instance argument, so a global instance is taken | S | Nov 28 |
| E117 | Nov 28 | a call's task lays a shared part outside the face under which it has its type, so a value moves with a spelling that converts | S | Nov 28 |
| E118 | Nov 28 | whether a clause's `where` block sees the signature's last instance argument turns on how another clause binds it | S | open (listed): narrowed on Nov 28 |
| E119 | Nov 28 | under a motive for each sort, a case whose name means constructors of two sorts takes both, and a pattern is dropped unread | S | Nov 28 |
| E120 | Nov 28 | `elim e [ … ]` is read over or under the signature's next implicit by whether that is written, so a hypothesis has another type and a value moves | S | Nov 29 |
| E121 | Nov 28 | under a catch-all, the first copy's recursion widens the others, so a term doesn't convert with the clauses written out, by the order of constructors | S | Dec 8; an absurd catch-all's block is left |
| E122 | Nov 28 | `grind` loses a lemma that ends in a dependent pair beside an idle function in the context, so a value moves with an unused variable | S | Dec 11: gone with the old elaborator |
| E123 | Nov 28 | in a call's task, an entry whose type is written as a pair of functions is no `↔` equation, so `simp` gives another term than with `↔` | S | Nov 28 |
| E124 | Nov 28 | whether a host's lent instances count in its term is decided by a scan of its spelling, so a value moves with a set's name or an identity | S | open (listed): narrowed on Nov 29 |
| E125 | Nov 28 | `first_of` takes for a tactic's no the refusal of a recursive call that waits, so a clause's value turns on how another clause is written | S | Dec 5 |
| E126 | Nov 28 | `first_of`, `rw` and `simp` take another lemma or place at `K a` than at `K tt`, with `a` of the unit type, so a value moves between spellings that convert | S | open (listed) |
| E127 | Nov 28 | a later run passes over a call that was refused at another goal, so `first_of` under `rw` takes its second call where the first passes alone | S | Dec 8 |
| E128 | Nov 28 | in a record's field or a section an unwritten instance argument counts as the innermost hypothesis, so `assumption` gives another value than with the binder written | S | Nov 29 |
| E129 | Nov 28 | behind a `pattern abbrev` an unwritten instance field stands elsewhere among the hypotheses than under its constructor, so `assumption` gives another value | S | Dec 11: gone with the old elaborator |
| E130 | Nov 28 | the recursion of a function goes by its calls' text, so an omitted implicit that is written out by its solution can give a function that doesn't convert with the first | S | open (ask) |
| E131 | Nov 29 | in a path constructor's face a written `coe` between indices is read as `fcoe`, which doesn't convert with that text elsewhere | S | Dec 11 |
| E132 | Nov 29 | a constructor's unwritten instance field stands last among a tactic's hypotheses, so `assumption` gives another value than with the field written | S | Nov 29 |
| E133 | Nov 29 | where a tactic's look-up of an entry's instance is refused it takes a hypothesis in silence, so `pub` on a declaration moves its statement | S | open (listed) |
| E134 | Nov 29 | a signature with a tactic's call in it states another type over a body whose blank needs the run that inverts eliminators, or once the body's hole is filled | S | Dec 10 |
| E135 | Nov 29 | `search` at a data type goes by the spelling of a solved blank, so a value moves with an idle `rw`, or with a recursive call's blank | S | open (listed) |
| E136 | Nov 29 | a mark that a case was left open is never put back, so beside `search` at data a value or a statement turns on another clause, or on a header | S | Dec 11: gone with the old elaborator |
| E137 | Nov 29 | under a low step limit another comparison spells a blank, so the value of a `search` at data differs between the default limit and `--step-limit 4000` | S | Dec 11: gone with the old elaborator |
| E138 | Nov 29 | inside a record declaration `search` takes a hypothesis for an earlier field's instance argument, so the field's type isn't what the same text says outside | S | open (listed) |
| E139 | Nov 29 | in a signature an ill-typed annotation in a `let`'s value that ends in `record {}` passes unread if a later call with a record's pattern in a tuple pattern is tried and dropped; this text since the cure of E132 | N | Nov 29 |
| E140 | Nov 29 | a local `elim` through an index equation is padded or not by its goal's level while that is a blank, so a term turns on whether the level is written | S | Nov 30 |
| E141 | Nov 29 | in an absurd clause a `pattern abbrev` is not held to its call, so the clause can cover more than it says | S | Nov 29 |
| E142 | Nov 29 | the fixity of an operator that a `where` block opens is asked of a cut copy that lacks the block's instance, so beside `first_of` an `infixr` chain is read to the left | S | Nov 29 |
| E143 | Nov 29 | in a pattern a `pattern abbrev` beside an operator of its spelling is read as the operator, where the term is refused as ambiguous | S | Nov 29 |
| E144 | Nov 29 | the rule on private names passes a `pub` signature by the order in which it meets an `abbrev` | N | Dec 8 |
| E145 | Nov 29 | a case of an `elim` in a shown body may name a private type's constructors | N | open (listed) |
| E146 | Nov 29 | after `unfold` a `where` function's own name means the import of that spelling | N | Nov 29 |
| E147 | Nov 29 | a candidate whose premise has a one-element type, with no instance in scope, counts as apart, so one of two fitting instances is taken in silence | S | Nov 29 |
| E148 | Nov 29 | a candidate at a cubical subtype of the class counts as apart, so the global instance is taken in silence | S | Nov 29 |
| E149 | Nov 29 | under a written motive a case may name a hypothesis at a dimension; using it panics | N | Nov 29 |
| E150 | Nov 29 | in an absurd case a named hypothesis that can't be served passes | N | Nov 29 |
| E151 | Nov 29 | an applied section of the operator that is being defined lifts the guard on an `elim`'s scrutinee, so a section and its λ have two values | S | Nov 29 |
| E152 | Nov 29 | a tactic that enters its goal takes the signature's unbound implicit for a hypothesis, so a value moves with η | S | open (listed) |
| E153 | Nov 29 | an `unfolding` line passes a private name on through a `pub` definition that the shown body doesn't name | N | Dec 8 |
| E154 | Nov 29 | `simp` under a law that permutes orders a clause's variables by their places in the compiled match, so a statement turns on another clause's recursive call | S | open (listed): narrowed on Dec 8 |
| E155 | Nov 29 | the check of a `pattern abbrev` solves an outer blank by a case that its clause doesn't take | S | Nov 29 |
| E156 | Nov 29 | the sealed constant of an `unfold … in` is closed over the variables that the spelling of its type and body names, so twins that convert get terms that differ | S | open (ask) |
| E157 | Dec 4 | an axiom among the arguments of a `use` line isn't listed or refused in a module that only passes the name on; whoever uses the name is refused; on the trunk since that day, as E21 was before | S | Dec 4 |
| E158 | Dec 4 | a private instance that a `use` line looks up reaches a `pub` signature, if the line isn't `pub`; on the trunk since that day | N | Dec 4 |
| E159 | Dec 5 | in a module that a host builds, a row of the host's table for a level that the module's line lacks is captured by a declaration's own level; on the trunk since that day | S | Dec 5 |
| E160 | Dec 8 | a check that is woken inside a recursive call's argument may name the scrutinee in a case, which its twin with the type written may not | N | open (listed): narrowed on Dec 11 |
| E161 | Dec 8 | under a catch-all, a tactic in a `where` function whose recursive call has a `_` picks another term in a later case than in the clause written out; on the trunk since that day | S | Dec 8 |
| E162 | Dec 8 | `rw` rewrites the base case of the recursive call that a clause leaves, so along a loop a value turns on how a convertible goal is spelled; on the trunk since that day | S | open (listed): narrowed on Dec 11 |
| E163 | Dec 8 | whether `rw` keeps a call folded turns on where a λ was made, so along a loop a value moves under `id` or at an instance; on the trunk since that day | S | Dec 9 |
| E164 | Dec 10 | under `first_of` a late look of `grind` takes a goal whose type is stuck, so a value moves with the mark `abbrev`; on the trunk since Dec 9 | S | Dec 13: each entry makes that look now |
| E165 | Dec 11 | a `com`'s line is read again under a tube's face, and a tactic's call in it picks another term | S | Dec 11: gone with the old elaborator |
| E166 | Dec 11 | in `(x y : let z = _ in …)` the second name gets the term that a call gave for the first | S | Dec 11: gone with the old elaborator |
| E167 | Dec 11 | in that binder the second name also takes the first's `unfold … in` constant, so its type is no reading of its text | S | Dec 11: gone with the old elaborator |
| E168 | Dec 11 | a `com`'s tube under `∨` is read as two terms that are never compared as written | N | Dec 11: gone with the old elaborator |
| E169 | Dec 11 | a tactic in an applied `use` line looks a private instance up | N | Dec 11: gone with the old elaborator |
| E170 | Dec 11 | a field of `(x → ih)`, or a pun, may be spelled like the function that is being defined | N | open (listed) |
| E171 | Dec 11 | an unused `where` lemma in a `mutual` block rests on an axiom that is neither accepted nor listed | N | Dec 12 |
| E172 | Dec 11 | an operator that is brought with two fixities takes the first line's, so the order of `use` lines moves the parse | S | open (listed) |
| E173 | Dec 11 | a name that an applied `use` line brings means the prelude's on the `module` line below it | S | as specified: such a line is read after the `mod` line |
| E174 | Dec 11 | the mark `pattern` passes at a record with the labels 0 and 1, though each use is refused | N | open (listed) |
| E175 | Dec 11 | a plug-in that drops a refused check keeps what it solved outside its call | S | Dec 11: gone with the old elaborator |
| E176 | Dec 11 | an entry of `first_of` that is no call passes where it waits | N | Dec 11: gone with the old elaborator |
| E177 | Dec 11 | an instance whose type is an `abbrev` for a function type gets its mark | N | open (listed) |
| E178 | Dec 11 | under `--allow-holes` an instance's mark, its privacy or a forced place is judged otherwise than once the hole is filled | N | open (listed) |
| E179 | Dec 11 | `rw` updates, and `grind` projects, a field that is private to another module | N | open (listed) |
| E180 | Dec 11 | `first_of` drops a call that refuses before it reads its list, so a hole and an ill-typed term pass | N | Dec 11: gone with the old elaborator |
| E181 | Dec 11 | `pub use` of a `ruleset` that lists an unaccepted axiom passes with none listed | N | open (listed) |
| E182 | Dec 11 | a clause on a path constructor is dropped where an index forces the value on its boundary, so a later clause wins | S | open (listed) |
| E183 | Dec 11 | a blank in a constructor that is short of a field, or in a section, is solved by the missing binder | S | Dec 11: gone with the old elaborator |
| E184 | Dec 11 | the bare name of a refused definition in the list of a call that `first_of` doesn't make is never read | N | open (listed) |
| E185 | Dec 11 | a host's line of arguments may hold a hole | N | Dec 11: gone with the old elaborator |
| E186 | Dec 11 | a λ's binder group with a face between the names gets two types from one call | N | open (listed) |
| E187 | Dec 11 | `cc` looks an entry's instance up in the call's context, past a nearer one | S | Dec 11: gone with the old elaborator |
| E188 | Dec 11 | a plug-in's or-else leaves the text after a refused call unread | N | Dec 11: gone with the old elaborator |
| E189 | Dec 11 | `use (M z) as Prim` among declarations makes `package.Prim.x` mean that module's `x` | S | Dec 11: gone with the old elaborator |
| E190 | Dec 11 | a record and an applied module under one name are read by the order of lines, or by their first leaf | S | open (listed): narrowed on Dec 12 and 15 |
| E191 | Dec 11 | inside its block a whole path to a constructor takes the block's parameter at an open type | S | open (listed): also in operator form |
| E192 | Dec 11 | `use` lines that compose to a level past the bound lose the line in silence | S | Dec 11: gone with the old elaborator |
| E193 | Dec 11 | a call in a type under `∨` is made on each side, and the terms are not compared | N | open (listed) |
| E194 | Dec 11 | a `use` line in a block names a module that an `open` further down covers | N | open (listed) |
| E195 | Dec 11 | the right to unfold that a block's `use` line gives stays after the block | N | open (listed) |
| E196 | Dec 11 | a face of an extension type names an outer dimension under `∀` | N | open (listed) |
| E197 | Dec 11 | a blank passes in an entry that holds a closed `unfold … in` | N | Dec 11: gone with the old elaborator |
| E198 | Dec 11 | text beside a refused call in a `let`'s value goes unread while a blank is open | N | open (listed) |
| E199 | Dec 11 | under `∨` a λ that waits in one branch turns the order in which the branches are lifted | S | Dec 11: gone with the old elaborator |
| E200 | Dec 11 | a catch-all's copies are keyed by their order, so one takes another's constant | S | Dec 11: gone with the old elaborator |
| E201 | Dec 11 | an eliminator that is handed to a task is read back with its arguments swapped | S | Dec 11: gone with the old elaborator |
| E202 | Dec 11 | `cc` puts another term in place of a written argument whose check waits | S | Dec 11: gone with the old elaborator |
| E203 | Dec 11 | a level blank from outside is solved inside an `unfold … in` | N | open (listed) |
| E204 | Dec 11 | a level that is left out is solved apart on each face, or in each copy | N | open (listed) |
| E205 | Dec 11 | an instance in an entry that is dropped is never looked up | N | open (listed) |
| E206 | Dec 11 | a refusal of scope is lost under a face that cannot hold | N | Dec 11: gone with the old elaborator |
| E207 | Dec 11 | a `pub` signature names a private record by the projection of a `pub` field | N | open (listed) |
| E208 | Dec 11 | the family of a constructor's path type is set with no look-up where it is an instance argument | N | open (listed) |
| E209 | Dec 11 | `grind` passes a level below its bound, past the largest level | N | Dec 11: gone with the old elaborator |
| E210 | Dec 11 | a column that another clause makes of `{a}` shifts `λ {a}` to a second binder of that name | S | Dec 11: gone with the old elaborator |
| E211 | Dec 11 | `first_of` goes on after a refused inner call inside a type in a shut body | N | Dec 11: gone with the old elaborator |
| E212 | Dec 11 | the type that a plug-in's call states is never compared, so a record with a private field is built outside its module | S | Dec 11: gone with the old elaborator |
| E213 | Dec 11 | a short constructor leaves its parameter unsaid in a binder group's type, which is read again | N | open (listed) |
| E214 | Dec 11 | a member of a block's `ruleset` loses the arguments of its `use` line after the block | S | open (listed) |
| E215 | Dec 11 | a path that the host refuses passes in operator form behind its module's name | N | Dec 12 |
| E216 | Dec 11 | a `use` line that is refused does not hide the instance that it covers | N | open (listed) |
| E217 | Dec 11 | a blank whose spine repeats a projection is solved, unforced | S | Dec 11: gone with the old elaborator |
| E218 | Dec 11 | a name with no entry, such as a recursive field, hides nothing from a tactic, which takes the hidden outer variable | S | open (listed) |
| E219 | Dec 11 | the name after `unfold` opens the outer definition though a clause's variable shadows it | N | Dec 12: it is the rule as specified |
| E220 | Dec 11 | at a subtype with no face a premise that is the goal is taken to have no fit | N | Dec 11: gone with the old elaborator |
| E221 | Dec 11 | the header of a host's block that holds a `ruleset` alone is not read | N | open (listed) |
| E222 | Dec 11 | `simp L at h` takes a marked entry after an inner step, though an unmarked one fits | N | open (listed) |
| E223 | Dec 11 | a host's later module enters a `module _` block again | N | open (listed) |
| E224 | Dec 11 | under a low step limit a type's derived definitions are refused, and `first_of` goes past `hlevel` to another term | S | open (listed) |
| E225 | Dec 11 | `rw` takes an entry whose side is its bare argument behind solved implicits | N | Dec 11: gone with the old elaborator |
| E226 | Dec 11 | a bound through an earlier bound passes the largest level | N | open (listed) |
| E227 | Dec 11 | in a copied catch-all a level that is left out differs from copy to copy | N | open (listed) |
| E228 | Dec 11 | a `pub` signature names a host's abstract definition under a generated name, or a generated member of a private type | N | open (listed): narrowed on Dec 12 |
| E229 | Dec 11 | a text and its instance part at data: `grind` takes a listed field at a variable family, and builds a value where it is written out | S | Dec 16: gone with the old tactics |
| E230 | Dec 11 | `rw` rewrites another place in a goal's twin by η | S | Dec 11: gone with the old elaborator |
| E231 | Dec 11 | the witness that `grind` gives moves with an idle `let` | S | Dec 11: gone with the old elaborator |
| E232 | Dec 11 | under `--allow-holes` an `abbrev` that unfolds a hole gets no seal | N | open (listed) |
| E233 | Dec 11 | `rw` fills an entry from its list though the side that it seeks is written, and rewrites another place | S | Dec 11: gone with the old elaborator |
| E234 | Dec 11 | a host's line of arguments under `unfold … in` is passed on as another definition's | S | open (listed) |
| E235 | Dec 11 | a recursive call's forced blank is read by the first copy of its clause, so the eliminator differs from its written twin's | S | Dec 11 |
| E236 | Dec 11 | `rw` under a binder passes over an instance that holds a solved blank | S | Dec 11: gone with the old elaborator |
| E237 | Dec 11 | a private value still reaches a public interface by a private helper's or field's type, a parent module's name or a host's tree | N | open (listed): narrowed on Dec 12 |
| E238 | Dec 11 | `rw` passes over the first instance where an implicit type is left out | S | Dec 11: gone with the old elaborator |
| E239 | Dec 11 | the value that `grind` takes from two hypotheses turns on the name of a bound dimension | S | Dec 11 |
| E240 | Dec 11 | η of a hypothesis's side moves the value that `grind` gives | S | Dec 11: gone with the old elaborator |
| E241 | Dec 11 | the order in which `simp` turns a permuting equation goes by an `abbrev`'s spelling | S | Dec 11: gone with the old elaborator |
| E242 | Dec 11 | the instance by which `rw` rewrites turns on the size of solved records | S | Dec 11: gone with the old elaborator |
| E243 | Dec 11 | `grind` gives two witnesses at two goals that convert | S | Dec 11: gone with the old elaborator |
| E244 | Dec 11 | whether the list or the match fills a blank of `rw` first goes by which implicits are written | S | open (listed) |
| E245 | Dec 11 | a call in a block's header takes another entry for a `pub` member than for a private one, so the header has two types | S | open (listed) |
| E246 | Dec 11 | a `pub use` line that gives terms passes on a private module by another path | N | open (listed) |
| E247 | Dec 11 | a library that the file's own does not declare is read, once a line brings its root under that name | N | open (listed) |
| E248 | Dec 11 | `antt fmt` joins two binders whose type holds a tactic that another module passes on renamed, and the statement changes | S | open (listed) |
| E249 | Dec 11 | the alias of a `use` line among declarations is not checked as a name | N | open (listed) |
| E250 | Dec 11 | `omega` enters a goal's instance binder and fills an entry's instance by a global one, though the binder fits too | S | Dec 11: gone with the old elaborator |
| E251 | Dec 11 | beside an idle record `search` fills a rewriting lemma's instance by that record's field | S | open (listed) |
| E252 | Dec 11 | inside a `mutual` block a member that is marked `instance` is no candidate, so an older instance is taken | N | open (listed) |
| E253 | Dec 11 | `search` with `arith` applies a lemma at depth 0 | N | open (listed) |
| E254 | Dec 11 | `rw L at h` passes over a recursion that a fired clause left at a variable, and rewrites a later place; a shape that real text can write | S | open (listed) |
| E255 | Dec 11 | `grind` enters a goal's instance binder and fills an entry's instance by a global one, though the binder fits too | S | open (listed) |
| E256 | Dec 11 | `first_of` in an abstract lemma goes on beside an entry's own blank, and a later definition that unfolds the lemma takes another value | S | open (listed) |
| E257 | Dec 11 | the matcher reads a lemma's record off another record with fields of the same names, so what `simp` rewrites turns on labels | S | Dec 12 |
| E258 | Dec 11 | `rw` looks at 64 ways to settle a lemma's instance, so past them it takes another place, in silence | S | open (listed) |
| E259 | Dec 11 | a row that a host lends keeps the levels of its module, so a group's own level takes their place | S | Dec 12: a stated contract of the option |
| E260 | Dec 11 | an idle `unfold … in` carries a parent's private axiom into a `pub` signature or a `pub use` line | N | open (listed) |
| E261 | Dec 11 | an `unfold … in` that a look-up or a search brings passes into a `pub` unfoldable body with no line | N | open (listed) |
| E262 | Dec 12 | a `pub` ruleset's member passes a private term that a search found in a late line's argument to other modules | N | open (listed) |
| E263 | Dec 12 | inside a call `hlevel` in an eliminator's first case speaks before a later case forces a blank, and gives another value | S | open (listed) |
| E264 | Dec 12 | a fixity line in a `where` block that declares no such operator passes, and does nothing, where an applied line brings the operator | N | Dec 12 |
| E265 | Dec 12 | what a plug-in is told of a module behind a facade's row turns on an idle declaration further down, and so does its value | S | open (listed) |
| E266 | Dec 12 | a child's `pub` line with terms passes on the parent's private type, constructor, field, `abbrev`, set or found value | N | open (listed) |
| E267 | Dec 12 | a path behind an applied alias reached a child module with none of the arguments, so another instance was looked up | S | open (listed): narrowed on Dec 12 |
| E268 | Dec 12 | `antt fmt` takes an operator's fixity from another section's alias of the same name, and the term changes | S | Dec 12 |
| E269 | Dec 12 | behind a name that is both a module and a type, an operator means the module's in infix form and the member in prefix form: a false equation passes under a warning that names the member, and under an allowed axiom ⊥ is accepted from source | S | open (listed) |
| E270 | Dec 13 | the editor's formatter reads the `mod` lines of an unsaved buffer's own module from the disk, so it can take another operator's fixity and change a term | S | Dec 13 |
| E271 | Dec 13 | below a section whose line gave a mounted library's name to an applied module, `antt fmt` still reads the name as the section does, and changes a term | S | Dec 13 |
| E272 | Dec 13 | for a file that the sources reach by a link, `antt fmt` reads the `mod` lines of another module, so it takes another operator's fixity and changes a term | S | Dec 13 |
| E273 | Dec 13 | a library's root file that is missing or can't be read counts as nothing, so under `open … use *` a name leaves the library for the opened field, an allowed axiom reads otherwise, and ⊥ is accepted from source | F | open (listed): narrowed on Dec 13 to a host's term, where another library's line that led to a plug-in tactic's own set is turned, or mounts are swapped |
| E274 | Dec 13 | a refusal inside an operator's hole or before an operand, such as a missing fixity, is dropped where another operator fits, so a text that the rules of operators refuse is read another way in silence; in an allowed axiom's statement, after a fixity line was dropped below, ⊥ is accepted from source | F | Dec 14: a missing fixity chooses no reading; a clash of declared levels in a longer operator's hole has one reading by the levels, as specified |
| E275 | Dec 13 | where a type's derived definitions meet a limit, or the type is refused, a path to a member goes on into the module of that name; the check fails, but queries answer | S | open (listed) |
| E276 | Dec 13 | a tactic's name among arguments is read as a call where a trial parse is refused, so a text means another term | S | Dec 14 |
| E277 | Dec 13 | an `unfolding` line turns which side of an index equation a match solves, so a value moves along a loop | S | open (listed) |
| E278 | Dec 13 | where a name is a type and a module, a path that a host lends behind it is passed by in operator form, so a value is another | S | open (listed) |
| E279 | Dec 13 | a plug-in's bracket and an operator of that spelling in one header are not refused, and the plug-in's is taken | N | open (listed) |
| E280 | Dec 14 | it stands for a class (see the head of this page); its own case: an operator that is hidden, covered further down or refused by a host leaves the table of operators, or a refused one stays and lends its level, so the text is read another way in silence, where the rules mean to refuse it; in or beneath an allowed axiom's statement ⊥ is accepted from source | F | open (listed): four cures were tried, and each refuses a notation that is defined from its own signs |
| E281 | Dec 14 | `open … use *` lends a name that a glob would bring and the file declares further down, so a term above means the field | S | open (listed) |
| E282 | Dec 14 | an edit that the editor offers for a hole is not as wide as the hole, so a `do` block behind it on the line moves against its lower lines, and another term changes | S | open (listed) |
| E283 | Dec 14 | with a host's plug-ins in hand, the formatter drops the parentheses round a name that is spelled like a plug-in tactic's word, and the term changes | S | open (listed) |
| E284 | Dec 14 | on a file's own module line the scan ends a plug-in's bracket by the counted pair, and the parse by the plug-in's extent, so a `mod` line in a comment there makes a private child nameable | N | open (listed) |
| E285 | Dec 14 | the editor's split at a hole above a catch-all clause drops the cases of path constructors, which pass to the catch-all | S | open (listed) |
| E286 | Dec 14 | the editor takes the names that a block's `use` line brings as free, so a split's new variable can be a constructor, and cases pass to a catch-all clause, or a helper's name hides another | S | open (listed) |
| E287 | Dec 14 | the editor's split copies a probe's text under a pattern that binds the split variable's name anew, so the text means another term | S | open (listed) |
| E288 | Dec 14 | a second project file below `src` mounts another folder under a library's name, so a check of the folder and a command on the file read one text two ways | S | open (listed) |
| E289 | Dec 14 | the guard against a project's path that reads as one folder and is another goes by characters alone, so `..` behind a link makes a check read another folder than the one in sight | N | open (listed) |
| E290 | Dec 14 | paths are written raw, so control characters in a folder's real name can forge or hide lines of a check or a print on a terminal | N | open (listed) |
| E291 | Dec 14 | a path at which AnTT can't look (too long, behind too many links, or closed to the reader) is taken as it is written, or for nothing there: a mount is served another library's folder, or an interface stands for a text that is there, so an allowed axiom reads otherwise and ⊥ is accepted; a module's second file is not read | F | Dec 24: a path that can't be read is an error and no longer nothing there, no mount stands below a module that does not parse, and a library counts as outside only if it does so before and after the check |
| E296 | Dec 14 | `antt fmt` writes through a link into another project's file by this project's fixities, so a term there changes | S | open (fix) |
| E297 | Dec 14 | beside an instance that was refused, or stopped at a limit, a tactic's look-up goes on without it, so a row takes another entry; the run fails, but the rows of the modules above say accepted, also of ⊥ under an allowed axiom | N | open (fix) |
| E300 | Dec 15 | `mod X {h} where` is both a first opening with a level and a later opening over an implicit parameter, so a hypothesis can read as a level, and a text reads as a proof of ⊥; where the first opening is out of reach the line begins a new block, and an axiom there loses its hypothesis | S | as specified; `antt info` shows the first opening's line |
| E301 | Dec 15 | `assumption` tries a goal in rounds (no fields, the fields within a count, all fields), and a round that can build a record does so before the next looks, so unused fields can change the value that is found; at data a note says so | S | as specified |
| E302 | Dec 15 | operators behind a path go by their spelling, in which the keyword `package` and a block named `«package»` are alike, so beside that block's operator a library's takes the block's meaning: a statement that is false as written passes, and under an allowed axiom ⊥ is accepted from source | S | Dec 22: the keyword and the block are told apart by the first segment, and each operator keeps its own spelling |
| E303 | Dec 15 | a header line that applies a module and brings the name of one of the file's own parameters is passed over in silence, so the name means the parameter | S | open (listed) |
| E304 | Dec 15 | the refusal of an operator's part that is also a name in scope forgets operators behind a module, so such a text passes in silence | N | open (listed) |
| E305 | Dec 15 | a mount inside the library's own tree that has no `mod` line gives way in silence to a row or a block of its name, where the same clash at the top is refused | N | as specified |
| E306 | Dec 15 | a private name of a block that a member of the like-named type covers gets no warning | N | open (listed) |
| E307 | Dec 24 | in a named block, `open … use *` lends a name that the block declares or brings further down, so a use above that line means the field in silence, where the rules refuse it: a line added below moves a statement above, and under an allowed axiom ⊥ is accepted from source | S | Dec 24: `*` lends no name that is refused at its place; so a use above such a line is refused, and says which line takes the name |

Not counted: a later opening of a block that does not list a parameter written `_`, as designed (Dec 15); the rest of an entry that `first_of` gives up after a refused call inside its list, which is unread by design and named in a note (Dec 3); a declaration that passed in a file that was refused; a value that turned on how a type is spelled (Sep 20), judged no wrong acceptance; left as no fault or as designed, two known faults (privacy, Nov 9), another (Nov 14; its rule has row E113 since Nov 28), a fourth's mark (Nov 11); gaps in the check of clauses shown only with a planted miscompile (Sep 26, 27, 30).

Faults that were caught in drafts, and never stood on the trunk, are not listed.
The sources of the rows that have no written description were read again: each stood on the trunk.
For C15, C21, A4 and E30 the run was on an unlanded tree, and that the faulty code was on the trunk is read.

## 3. The nets

Where a row speaks of the kernel, it is the old one.
Figures marked "night" are of the night to 2026-12-07, read from that night's logs.

| net | figure |
|---|---|
| fixtures accept / refuse | **2,071 / 1,716** on Nov 24 (`overview.md` has today's; core 919 / 1,022; native 37 / 42; surface 1,115 / 652); matches 2,139 files, calls 123 |
| Rust tests | 9,982 `#[test]` (kernel 1,280; 44 ignored) |
| reference checker | 9,805 lines (kernel 25,539), no dependency, from the docs; 68 logged limits to its independence; **18 wrong yeses of its own**, two shared with AnTT (T5, K4), one a proof of `Empty`; sees "bugs in the kernel's code, not in the rules" |
| the same, a night's run | yes: `std` and the ports **100,661**, Rattle's logic 181,777 (AnTT's own beneath included); **refused 0**; unanswered 1,318, and 11,123 rest on those; the four libraries in `lib`'s folders, in a second run, repeated that day at the same commit, refused 0, unanswered 15; two texts 34,402 of 34,404; seven of eight crates whole (the night before), 961,240 items, refused 0, unanswered 3,691, and 254,759 rest on those. By a second road, over `std`, the ports, the four libraries in `lib`'s folders, the built-in modules and the accepted fixtures that stand alone: 125,574 of 125,605 accepted, 17 axioms assumed, 14 items let go unanswered, no difference |
| the same, over Rattle's crates | four nights to Nov 25, eight crates a night: 15 of 32 runs whole (14 crates; **1,210,015** items, **refused 0**; unanswered 3,830, and 106,013 rest on those); 17 cut at their hour |
| laws, nine families (subject reduction, equivalence, substitution, faces, congruence and more) | **13,462,181 decided, 0 violated**, 358,362 undecided and 493,318 skipped, the two libraries of reals included; 122,880,655 more on altered texts, with no find; the laws of matches on 39,996 conversion and 30,959 substitution pairs, one of them flagged and not yet traced |
| altered texts, nightly since Nov 14 | 199,431 edited texts, 73,625 respellings, 282,878 values; 24 of 24 controls fired (night) |
| cache oracles | 627 + 212 scenarios, 0 failures; 30 edits of the logic and 16 trials through Rattle's driver, no difference; 13,144 warm checks; of 9,554 edits of `lib` 18 left a header line or rows that a fresh check doesn't, with no verdict moved (mended that day; new seeds still find a few such differences, none in a verdict) (night) |
| the kernel's two locks | Nov 26: 78 planted points in 21 scenes, 2,560 real limits, races; no wrong yes from anything that can unwind; three with planted panics alone, refused since then |
| the rules against the code | Nov 26, read both ways: 364 of 376 rows of the map, 621 texts on two builds; nothing false admitted |
| cache, attacked under threads | Nov 25: some 47,000 compared runs and steps, 3,300 kills; no wrong yes; of seven planted faults six caught, one masked (argued) |
| cache, its listed faults turned round | Nov 25, 39 faults, 11 of them not tried: some 9,900 checks over a cache held against fresh ones; one wrong yes |
| cache, beside the week's cures | Nov 27, two hours: 41,000 comparisons by hosts, 19,000 steps on the command line; five wrong yeses; five planted faults caught |
| instances of admitted lemmas | Nov 27, by program: 83,000 instances (a variable replaced in statement and proof; 23,000 of them in proofs by clauses or recursion) over the libraries, Rattle's logic, writers' texts and made-up texts; no panic; with no tactic none of 5,300 falls in the libraries; in fresh writers' proofs `rw` and `simp` fall at four in a hundred, `grind` and `grind_qf` at two, the other tactics at one in two hundred |
| cache, honest use alone | Nov 27, ninety minutes, on where look-ups fall back while a module is stopped, refused, absent or half loaded: some 70,000 comparisons under test hosts, 9,600 edits on the command line, 3,100 racing checks; no false report in an accepted run, one stale module in a refused run, one difference of order at a count of steps; eight of nine planted faults caught. Not tried: Rattle's driver, the editor's road, a row's axiom mark |
| slips on the left of clauses and in declarations | Nov 27, by program: 77,000 and 133,000 altered texts; one internal error. Of 4,108 texts with an altered declaration that pass, the second checker refuses none; 26 have an item without an answer, 5 weren't printed |
| who read and attacked | agents of one family of models; from Oct 14 to Nov 27 the attacks went less deep by our reading (not measured), while a third of the kernel's lines changed. A reread of whole mechanisms began on Nov 27; it and the attacks and trials that followed drew rows K4, T7 to T9, C45 to C68 and E46 to E156 |
| what is left, guessed | Nov 28, three separate estimates: 150 to 200 wrong yeses (their ranges run from 60 to 600); one to eight false statements through the cache or hosts; none to two faults in the kernel |
| the front end, once more | Nov 29, three attacks of some 40 minutes each, on declarations, blanks, and matches and calls, with this record in hand: eleven new rows (E142 to E152), none false; two more came from comparing AnTT with a trial elaborator (E140, E141) |
| splits under faces | Dec 2, some 35 minutes, after the night's search had drawn a panic in the laws' program (its question was ill posed): 5,750 core files, no panic at admission; 2,436 false texts refused, 588 true twins admitted; from surface text an internal error of the elaborator, in eight places, nothing admitted |
| planted text, nightly since Nov 28 | a program plants ill-typed or unresolved fragments at every place of the accepted fixtures: 265,348 in the first night, 286,275 in the last; admitted only in dead text, by design, or at listed faults (night) |
| parallel oracles | five programs; whole gate and night, not `--landing` (`devloop.sh`); no count found |
| mutation, first | Sep 29: 18 of 182 passed. Oct 2: 179 of 220 caught; aimed at blind spots **57 of 179** |
| mutation, again | Oct 9-10: 193 of 218; **165 of 179** (3 gone, 11 pass). Laws: 43 of 43 (Nov 16); 8 of 82 more unseen |
| mutation, last | Nov 25, in kernel and native lines newer than Oct 10: **130 of 149** caught; of the 19, eight let a false or ill-formed text in, and the reference checker saw none of the 14 that it reaches; **145** once tests were written for the misses |
| where the nets are thin | of 112 cases where a bug planted in the elaborator had an effect nothing in AnTT saw 41, 25 of them false as written (Nov 11); in the cache, of 319 records of a read silenced on Oct 20, 41 turned a test red (35 lost a read on our libraries: tests saw 25, and 34 since), and of 21 faults on Nov 22, 13; of six slips planted in both checkers two passed a ⊥ |
| readings of the kernel | Oct 2: read whole twice; 308 texts written, no wrong verdict |
| attacks | daily from Sep 3 to Oct 15, then on risky changes. 669k declarations (Sep 4); 225,705 programs nightly, 9,910 of them found dead at a parse or import error (Sep 28); ~2,000 false texts, none admitted without a hole (Oct 6); 57,815 (Nov 10) |
| Miri; race detector | appendvec alone (588 lines), Dec 7, two models, 16 seeds, not nightly; once there (Sep 15), clean on the pool of threads before it landed (Nov 24), in no night |
| each kernel change | tests, second opinion (5 mutants a fixture), API-misuse tests, a sample of the laws, one review. `--kernel` rests on whoever starts the gate; attacks run after the landing (`devloop.sh`, and scripts outside this tree) |
| each night | whole gate, reference, laws, cache oracle and watch, recursion audit, debug against release, altered texts, planted faults (scripts outside this tree) |


## 4. Argued, not proved

No proof of the old or the new kernel exists (`kernel/proved.md` is of another), and some forty open known faults are marked "unproved".

- The new kernel's devices for cost each have a contract of two sentences, argued, and a build that turns most of them off for tests (`kernel/judge.md`).
- The old kernel answers from memory in 63 places, nineteen of them on one argued premise; no fault is found there.
- The cache's record of what was read is taken to be whole, and cached items are not typed again.
- Enabled extensions are trusted, and no trusted code holds a term to its text.
- The boundaries of stuck applications are argued.
- Release builds trust derived eliminators and a declared record's list of the fields that each field's type names (`debug-only-checks.md`), and until Nov 24 `-j` trusted forked copies.
- That `lem` and `ac` are consistent with the theory is expected, not proved; the model that the rest leans on does not serve them (`soundness-ledger.md`, item (vi)).
- Outside every published theorem (`soundness-ledger.md`): decidability and canonicity of the rules for V and composite types, the combination of the logics, η at an empty type, arbitrary boundaries, injectivity and unique types, tubes without validity that are more than equations.

## 5. Rattle's audit

Rattle's standing audit attacks AnTT through Rattle's driver, with false contracts, damaged folders, killed runs and oracles.
Against AnTT it found a known fault and another's case, both of what a text means, and one fault in a draft; it has found no wrong yes in the kernel, and it missed one draft's wrong yes.
This record covers AnTT alone: a host's own front end, Rattle's included, is outside it.

## 6. The public record of other systems

Read on 2026-11-24 in each project's own pages, or counted on a copy of its source; label counts are floors, from stored copies of issue headers.
Code lines are without blanks and comments.

| System (age) | Soundness bugs it lists or labels itself | Newest | What a verdict rests on, code lines | Independent checker, proof of the kernel |
|---|---|---|---|---|
| **Lean 4** (Lean 2013; Lean 4 released Sep 2023) | **8 named soundness bugs fixed Jul–Sep 2026**: 5 in [4.33.0's list](https://lean-lang.org/doc/reference/latest/releases/v4.33.0/) (#14498 #14577 #14609 #14613 #14616; #14607 only "possible"), 3 in [4.34.0](https://lean-lang.org/doc/reference/latest/releases/v4.34.0/) (#14806, #14807 with #14843, runtime #14838). A ninth, an old GMP (#14833), was taken to False in the [Aug 24 postmortem](https://leodemoura.github.io/blog/2026-8-24-postmortem-for-the-kernel-soundness-bug-hunt/) (search extract). Earlier: two before release, one in May 2025 ([Hales](https://terrytao.wordpress.com/2026/10/09/what-mathematicians-should-know-about-the-lean-theorem-proverquestions-of-reliability-and-ai/)); lean4lean's proof work found one ([arXiv 2403.14064](https://arxiv.org/abs/2403.14064); may be one of those) (search extract). None reported against Lean 3's kernel. Label totals (`soundness`, `runtime-soundness`, new in Aug): not found | [4.34.1](https://lean-lang.org/doc/reference/latest/releases/v4.34.1/), 24 Sep 2026: two runtime faults that "could" extend to False. None named in 4.35.0-rc2, 4.36.0-rc1 or 4.37.0-rc1; the final 4.35.0 and 4.36.0 notes not read whole | src/kernel **5,850** (master of 19 Oct, 4.37.0-dev); 6,166 at 4.30.0, **about 20,000** with the runtime and util files it includes, plus GMP, the .olean loader and 74 functions compiled from Lean. Whole: src/Lean 190,115 (Elab 52,455, Meta 68,501) + C++ 29,132 | **The strongest here.** 4.35.0 (12 Oct 2026) ships `lake check` and four more kernels, nanoda, lean4lean, con-leche, con-ron ([de Moura, 15 Oct](https://leodemoura.github.io/blog/2026-10-15-lean-now-ships-with-verified-kernels/)) (search extract); [con-leche](https://arena.lean-lang.org/checker/con-leche/) has a consistency proof and [con-ron](https://arena.lean-lang.org/checker/con-ron/) is proved to refine it. [Kernel Arena](https://arena.lean-lang.org/): **25** checkers besides the official one and a parse-only control, 14 of them time Mathlib; 72 must-reject tests. nanoda's logic 4,824 |
| **Agda** (1999; Agda 2 2007) | 2.9.0's notes list **21 "Consistency issues"** closed ([notes on Stackage](https://www.stackage.org/package/Agda), stored 18 Nov). 13 of the 21 are labeled `false` and `artificial`. Notes 2.5.4–2.8.0 name 16 more by title. Label `false`: **at least 27** issues among the 605 stored ones numbered #7381–#8760 (older numbers not yet read), opened 2024-10-16 to 2026-08-28; 5 were open when stored | #8834, opened 13 Oct 2026, closed for 2.9.0 (13 Nov) (search extract) | No separate kernel: TypeChecking **52,925** + Termination 1,953, of 104,292 (2.8.0, Hackage tarball) | None in use; [agda-core](https://github.com/jespercockx/agda-core) is "still fragile" |
| **Verus** (license dated 2021; first stored issue Jan 2022) | Label `soundness`: **at least 97 issues**: 45 of the 911 stored ones up to #2974 (2022: 8, 2023: 12, 2024: 7, 2025: 8, 2026 to 23 Sep: 10) and 52 numbered #3023–#3566, 1 Oct–18 Nov 2026 (search extract). The label also covers library specs and tool faults | [#3566](https://github.com/verus-lang/verus/issues/3566), labeled 18 Nov 2026 (search extract) | Nothing re-checks a proof. rust_verify 32,848 + vir 47,257 + air 9,308 + builtin 2,153 + macros 23,905 = **115,471** (8bf68ee, 2 Nov 2026; in-file tests not removed), plus vstd's assumed specs, Z3 (src 508,713 at 4.16.0, of which tests 27,507) and rustc | Not found |
| Dafny (2009) | Release notes 3.4–4.11.0 name 6 verifier soundness fixes (#1619 #4700 #4844 #5876 #6060 #6164). Label (`severity: soundness (logic)` in 2024): total not found | 4.11.0, Aug 2025 | DafnyCore 151,939 (Verifier 19,695, Resolver 23,115); Boogie 82,796 without unit tests; Z3 | Not found |
| F* (2011) | Label `kind/unsoundness`: total not found; #4476 and #4485 of 25 Aug 2026 carry it | Aug 2026 or later | typechecker 30,190 + smtencoding 8,671 + syntax 11,756 (2026.03.24); Z3 | Not found |
| Isabelle/HOL (1986) | "one error every 10 years": 2005, 2015, 2025 ([Paulson](https://lawrencecpaulson.github.io/2026/01/15/Broken_proofs.html)) | Feb 2025, "not a kernel bug" | Not found | A verified, inefficient checker for proof terms ([arXiv 2104.12224](https://arxiv.org/abs/2104.12224)) |


**Lean's eight, one by one**, read on 2026-11-25 in stored copies of the release notes ([4.32.1](https://lean-lang.org/doc/reference/4.33.1/releases/v4.32.1/), 4.33.0, [4.33.1](https://lean-lang.org/doc/reference/4.33.1/releases/v4.33.1/), 4.34.0) and of each fix's description. `comparator` is Lean's tool for checking an exported proof. How long each had stood is on no page that we read.

| fix | reaches `comparator` | what its pages say | outside checkers | found by |
|---|---|---|---|---|
| [#14577](https://github.com/leanprover/lean4/pull/14577) | yes | "an axiom-free proof of False" ([#14576](https://github.com/leanprover/lean4/issues/14576)), met in a claimed disproof of Collatz | a week-old nanoda passed it, by a bug of its own ([an excerpt of the postmortem](https://tildes.net/~comp/1vep/postmortem_for_lean_kernel_soundness_bug_14576); the postmortem itself not read) | an outside reviewer |
| [#14613](https://github.com/leanprover/lean4/pull/14613) | yes | "`False` with no axiom dependencies"; "can only be produced with metaprogramming" | nanoda rejects it | not named |
| [#14806](https://github.com/leanprover/lean4/pull/14806) | yes (inferred) | "A crafted input used this to … derive `False`" | both exploits "caught by nanoda" | OpenAI |
| [#14807](https://github.com/leanprover/lean4/pull/14807) | yes (inferred) | "`False` derived" | "also accepted by nanoda" | OpenAI |
| [#14838](https://github.com/leanprover/lean4/pull/14838) | yes (inferred) | a 32-bit count overflows, with 18 GB; "could be extended into a proof of False" | kernels not on Lean's runtime were not affected | OpenAI |
| [#14498](https://github.com/leanprover/lean4/pull/14498) | no | "a malicious metaprogram can prove `False`", in the same process | not in nanoda | a reporter who addresses "the maintainers", with a model ([#14484](https://github.com/leanprover/lean4/issues/14484)) |
| [#14616](https://github.com/leanprover/lean4/pull/14616) | no | "`False` with no axiom dependencies"; metaprogramming only | not said | not named |
| [#14609](https://github.com/leanprover/lean4/pull/14609) | no | a `partial` definition usable from safe code; "can only be exploited using meta-programming" | not said | not named |

"Inferred": 4.34.0 says of its three that "they matter when checking proofs that arrive from an untrusted source".
We found no grade of risk for Agda's; at least 13 of its 21 carry the label `false`.

Labels are not proofs of false.
Verus's `soundness` also marks faults of library specs and of tools; Agda's `artificial` means "Found by active search for a problem".

**Fair:** every system here has had soundness bugs, the oldest included; AnTT's kernel is larger than Lean's, and is half of Agda's type checker; in Lean as in AnTT a statement's meaning passes through an elaborator, so a count that takes all of AnTT should take all of Lean; Lean has outside checkers, two with proofs, and thirteen years of users, and AnTT has neither.
**Unfair:** "antt has had fewer bugs" (three months against years); a kernel set against a whole system, either way; "Verus has 97 holes".
