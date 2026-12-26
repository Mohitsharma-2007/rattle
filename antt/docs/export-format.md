# The stored items of a session, as bytes: the export format

What `crates/antt-export` writes, for checkers outside AnTT. No proof says that what AnTT accepts is derivable in the written theory (`docs/kernel/`). It can be tested item by item: a program outside AnTT annotates an admitted item as the theory's formers are annotated, and a small proved checker judges the result. For that one needs the item as the kernel holds it, and something to hold the written bytes to.

**The idea.** AnTT has a content hash of every item. (Its cache goes by other hashes, which cover the names of bound variables too. Those are not exported.) A definition has two, of its interface and of its body (a definition whose body is withheld has only its interface digest, and a whole-file export refuses a session that holds one; section 4). A data or record declaration has one. They are made outside the kernel, from the kernel's public API (`crates/antt-text/src/digest.rs`: `Hashed::iface_hash`, `body_hash`, `data_hash`, `record_hash`). Each digest is the SHA-256 of a MESSAGE, a tagged, self-delimiting encoding of the item's terms. The file holds each digest, as `antt_text::digest` gives it, and the message, written a second time by this crate over the kernel's public API. A reader hashes the message as it stands, compares, and then decodes it.

**What is believed and what is checked.**
- CHECKED by a digest: every message. `src/stream.rs` and `src/message.rs` write them, and a slip there shows as a digest that does not match. Through its message a reader also checks an item's KIND (the message's first string) and a record's and a data declaration's NAME (it is in the message). Of admissions it checks this much: an item said to be 2 is a definition whose body's message is "antt def assumed", and a definition said to be 1 has a body, or is a sealed constant or a proposition symbol (its body's message is "antt def sealed" or "antt def symbol"). It cannot see a 2 written as 3.
- BELIEVED, since nothing in a file can check it: that the digests were made of this session's items, as its kernel holds them (the kernel itself hashes nothing, so no digest is its word); that the list holds every item of the session, nothing more, in the kernel's order (a reader sees only that an item stands after what it names); EVERY ITEM'S ADMISSION, beyond the little said above (no digest of a declaration covers its admission); and, of a definition, WHICH INTERFACE DIGEST, WHICH BODY DIGEST AND WHICH NAME BELONG TOGETHER. The two messages of a definition have no field in common, and neither holds its name. So a file in which two definitions' bodies are exchanged, or their names, from which an item that nothing depends on is left out, or to which a copy of a definition is added under a new name, is made of genuine digests, and a reader cannot in general tell it from a true one. (It can where the level arity, an admission, the order or the mentions give the exchange away; and the mentions can be rewritten.) Nor is anything in a file a secret of the kernel's: whoever writes one can give an assumed definition a body, that body's true digest and admission 1. Also believed: the header's byte for the trust report and its two strings.
- UNDER NO DIGEST: section 5's fields. A reader can hold much of them to the messages, and an item's mentions to the names in its streams; `tests/common/reader.rs` does, and lists at its head what it holds. Such cross-checks catch a slip of the writer's. They do not make a file trustworthy: the mentions can be rewritten to fit. Of a definition's name a reader sees only that each name a stream uses is that of some earlier item of the right kind and level arity, and that the mentions agree. That catches a slip that gives one definition another's name only if some dependent mentions one of the two and not the other, and it catches no slip in the name of a definition that nothing names.

Who is believed: `src/lister.rs`, which copies the list, the names, the admissions and the byte from the kernel's public API, asks `antt_text::digest` for the digests, and is kept small enough to read; `antt_text::digest` and this crate's second writing, for reading the kernel's arena truly (a slip in one encoding shows against the other, but both read through the same public API); `src/beside.rs`, for the names in section 5 that nothing holds; the loop of `src/file.rs` that puts an item's kind, name and admission before that item's digests and messages; and the command that made the session. `tests/asks_the_kernel.rs` holds the lister and that loop to the kernel in what they pair, count and order: it reads each exported file back and asks the kernel about each item by its name, where the lister goes through the kernel's lists by position. `tests/command.rs` starts the command.

What a digest identifies: an item's terms as trees, not the item. Two definitions with equal level arity, type and body have equal digests, however their terms share. A name inside a message is only a name: no digest covers what the item named IS, so replacing an item whole leaves its dependents' digests valid.

What would leave less to believe: a digest over a definition's name and its digests, and one over the session's list in order. There is none today. To be the kernel's own word, they would have to be made in the kernel crate, which hashes nothing.

Sections 1 to 3 DESCRIBE what `antt_text::digest` does. They change only if its encoding does, which moves every digest; its comment on its tags is "never renumber, only append". `tests/digests.rs` holds the second writing to its digests over every item of every accept fixture, and to the public `digest::hash_term` over the subterms of some. `tests/other_sessions.rs` does the same for an assumed definition, and for what no core fixture has: items on trust, a native literal. `tests/common/reader.rs` is a reader written from this page; `tests/reads_back.rs` has it take every byte of those files to pieces.

## 1. Primitives
| name | bytes |
|---|---|
| u8 | one byte |
| u32, u64 | little-endian, fixed width |
| str | u64 length in bytes, then the bytes (UTF-8) |
| bytes | u64 length, then the bytes |
| level | u64 constant n; u32 count k; then k times (u32 parameter, u64 offset), STRICTLY increasing in the parameter: the normal form max(n, α₁ + n₁, …), which is canonical and SATURATED: n ≥ every nᵢ, so α + 1 is written with constant 1. A parameter is its position among the enclosing item's level parameters; in a data declaration's elim_ty, and in no other root, the parameter numbered exactly the level arity also occurs: it is κ, the motives' level |
| levels | u32 count, then that many level |

## 2. The stream of one term (one ROOT)
Pre-order. Each node the first time it is reached: one RECORD (a tag byte, its own data), then the streams of its children in the order given. A tree met again: tag 0 and the u32 ORDINAL of its first occurrence. Ordinals count first occurrences from 0, in the order written; a back-reference takes no ordinal. Two nodes are the same tree if their records are equal and their children are the same trees, so the stream does not show how the kernel's arena shares. The table of trees met is fresh for every root. After the root's stream, inside a digest, comes the END byte 255.
BACK-REFERENCES. Any node can be one, a leaf too. EVERY tree that was written before under the root is one, so a tree has one stream, and a reader can re-encode a tree to its digest. A back-reference may stand under a different number of binders than the first occurrence; its indices are read as they stand, unshifted. It never names an ancestor, so the node it names is complete.
DECODING is by recursive descent only: nothing marks where a child's stream ends but its own structure (a whole record tree, or the 5 bytes of a back-reference). A byte that the tables of tags below do not list is no form where a tag is due: refuse.
WHAT HOLDS OF WHICH ITEMS. Of every admitted item, on trust too (the kernel's scope pass): variables are bound, names refer to items that exist, each reference has the number of levels the table gives, level parameters are below the arity (but for κ in a data declaration's elim_ty: section 1), there is no Meta, and every term is a raw term of the grammar, of the class that its place asks for (`docs/kernel/raw-terms.md`): among other things a Bind at a bound position and nowhere else, Con's count and that its constructor has no dimensions, that PathCon's has some. What this page says beyond that of an item's SHAPE holds of CHECKED items (admission 1), and of the TYPE of an assumed definition (admission 2), which the kernel checks, since only typing asks for it: distinct field names, but in a dead position (below); that an external field names no sort of its own declaration.
BINDER, DIMENSION AND LEVEL-PARAMETER NAMES ARE NOT WRITTEN. Variables of every sort (terms, dimensions, cofibrations, proofs) share one de Bruijn numbering by INDEX; index 0 is the nearest binder.
"↑" marks a child that stands under one more bound variable than its parent. A record TYPE's k-th field stands under the k earlier ones (index 0 there is field k − 1), with no record between. A position whose hypotheses cannot hold together holds any raw term of the class that its place asks for, and NOTHING HAS TYPED IT, in a checked item too (`docs/kernel/cubical.md`, dead positions). A reader that computes with an item's terms must not enter such a position. (What AnTT reads back has the empty Sys there, as in `V 1 [] B []`.) A face or a hypothesis binds NO variable: a Sys's branches, SubTy's u, V's A and e stand under no more variables than their parent. In the stream a Bind is a record of its own, a direct child of Coe, FCoe, TCoe, HCom, Box or Cap, and the variable is bound between the Bind's record and its body. (The kernel's Terms::children_under skips the Bind for all six: it is not the stream's child list.)

| tag | form | own data after the tag | children, in order |
|---|---|---|---|
| 0 | back-reference | u32 ordinal | none |
| 1 | Var | u32 index | |
| 2 | Def | str name; levels, as many as the definition's level arity | |
| 3 | Let | | type A; definiens t; body u ↑ |
| 4 | The | | type A; term t |
| 5 | Type | level | |
| 6 | Pi | | domain A; codomain B ↑ |
| 7 | Lam | | body ↑ |
| 8 | App | | function; argument |
| 9 | RecTy | u32 count | for each field: str name, then its type (under the earlier fields) |
| 10 | Rec | u32 count | for each field: str name, then its term |
| 11 | Proj | | the record term; THEN str field name, after that term's whole stream |
| 12 | Meta | u32 | never in an admitted item |
| 13 | DataTy | str sort name; levels, as many as the declaration's level arity | |
| 14 | Elim | str sort name; levels, one more than the declaration's level arity (the motives' level last) | |
| 15 | Con | str sort name; str constructor name; u32 count | the constructor's fields, all of them and nothing else: no parameters. Only for a constructor without dimensions |
| 16 | RecordTy | str record name; levels, as many as the declaration's level arity | |
| 17 | PathCon | str sort name; str constructor name; levels, as many as the declaration's level arity. Only for a constructor with dimensions: a constant, whose arguments (the parameters, the fields, the dimensions) are given by App; it may stand with fewer of them, or none | |
| 52 | Lit | str extension name; bytes payload | |
| 53 | CofSym | str the name of the proposition symbol's declaration (`kernel/sealed.md`). No levels | |
| 20 to 51, 54 | the cubical forms | u32 count of children | the children |

The cubical forms, each "tag, u32 count, children". The count is the number of DIRECT child streams, flat, and is written for the childless and the fixed-arity forms too: a Sys of 2 clauses has count 4. What the arena enforces: ExtApp ≥ 2; TCoe ≥ 4; Sys even; HCom and Cap ≥ 4 and even; Box ≥ 4 with (n − 4) a multiple of 3; VIn 6; VProj 5. At a bound position the encoder does not demand a Bind; the scope pass does, so in every admitted item it is one.
| tag | form | children, in order |
|---|---|---|
| 20 IType, 21 I0, 22 I1, 23 CofType, 27 CofTop, 28 CofBot, 30 Prf | | none (count 0) |
| 24 CofEq, 25 CofAnd, 26 CofOr | | left; right |
| 29 PrfType | [φ] | φ |
| 31 Bind | a bound position of a cubical form | body ↑ |
| 32 ILam, 33 CLam | λ over 𝕀, over 𝔽 | body ↑ |
| 34 LamP | λ[φ] | φ; body ↑ (the proof variable) |
| 35 Ext | one dimension of an extension type | the next Ext, or the ExtBody ↑ |
| 51 ExtBody | | family A; boundary (a Sys) |
| 36 ExtLam | one dimension of ⟨ī⟩ | body ↑ |
| 37 ExtApp | e @ r̄ | e; r₁ … rₙ (no boundary) |
| 38 SubTy | A [φ ↦ u] | A; φ; u |
| 39 InS | | t |
| 40 OutS | | t (likewise) |
| 41 Sys | [φ₁ ↦ t₁ \| …] | φ₁; t₁; φ₂; t₂; … |
| 42 Coe, 49 FCoe | | r; s; Bind(x. A); t |
| 43 HCom | | r; s; A; cap; then for each tube φₖ; Bind(x. bₖ) |
| 44 V | | r; A; B; e |
| 45 VIn | | r; A; B; e; u; v |
| 46 VProj | | r; A; B; e; t |
| 47 Box | | r; s; A; a; then for each side ψₖ; Bind(z. Bₖ); uₖ |
| 48 Cap | | r; s; A; t; then for each tube φₖ; Bind(z. bₖ) |
| 50 TCoe | | r; s; Bind(z. a Spec); t; e₁ … eₙ |
| 54 Spec | the line of a TCoe | the sort, a DataTy; its parameters |
The encoder's comment on the tags: "part of the encoding: never renumber, only append". The order inside each run is the one `enum Tm`'s comments give (`crates/antt-terms/src/syntax.rs`) and the checker reads.

## 3. The digests (SHA-256)
| digest | the message |
|---|---|
| a definition's interface | str "antt def iface", or of a sealed constant str "antt sealed iface"; u32 level arity; stream(type); 255 |
| a proposition symbol's interface | str "antt symbol iface"; u32 0; stream(`𝔽`); 255; stream(bound); 255 |
| a definition's body | str "antt def body"; stream(body); 255. NO level arity |
| an assumed definition's body | str "antt def assumed" |
| a proposition symbol's body | str "antt def symbol" |
| a sealed constant's body | str "antt def sealed". (Its interface is made as a definition's is, under a first string of its own: a reference to it has the type `A` of its declared `A [ψ ↦ u]`, `kernel/sealed.md`) |
| a record declaration | str "antt record decl"; str name; u32 level arity; level (its universe); stream(formation_ty) 255, which is `(params) → Type` at that universe; then for params and for fields: u32 count, and for each entry str name, stream(type) 255 |
| a data declaration | str "antt data decl"; u32 level arity; level (its universe: one for all its sorts; each formation_ty ends in Type at that level); u32 number of sorts, and for each: str name, u32 number of indices, stream(formation_ty) 255, stream(elim_ty) 255; u32 number of constructors, and for each constructor, one after the other, all of: str name, u32 sort, u32 dims, stream(ctor_ty) 255, stream(ctor_tm) 255, [only if dims > 0: u32 number of faces, possibly 0, and for each face either (u32 0, u32 dim, u32 end) for i = ε or (u32 1, u32 lo, u32 hi) for i = j, then stream(the face's term) 255], stream(iota.lhs) 255, stream(iota.rhs) 255; the last two whatever dims is |
| any subterm, for testing an encoder | the public digest::hash_term: stream(t); 255, with no prefix |
A definition's own NAME is in neither of its digests. A data declaration's params (nor their number: it is formation_ty's Π count less the indices), fields, kinds, target indices, sort_tm, fn_ty, composes, indexed_hyps, method_index and the dimensions' names are not written; the terms among them occur inside the derived types. The three that are not terms are functions of what section 5 holds: a field `composes` along the earlier fields exactly if its type as stored has a free occurrence of one of them; `indexed_hyps` says that some recursive field is at a sort with indices; `method_index` is the constructor's place among all the declaration's constructors, whatever their sort, from 0: the message's order. A record's PARAMETER and field names ARE written. In a checked item the field names of one record type, record term or record declaration are distinct, but in a dead position (section 2); so are a record declaration's parameter names, and no field bears a parameter's name.
READING THE FIELDS. u32 sort: the position among this declaration's sorts. Con's and PathCon's "sort name" is the constructor's own target sort's. A Face's dim, lo, hi are POSITIONS among the constructor's dimensions, 0 the first written, the reverse of the de Bruijn index (dimension d is index nd − 1 − d); end is 0 or 1; lo < hi. A Lit's payload is opaque to the kernel.
THE SCOPE OF EACH ROOT (needed to read a Var). A definition's type and body: closed. Record: formation_ty closed; parameter k under the k earlier ones; field i under all parameters and the i earlier fields. Data: formation_ty, elim_ty, ctor_ty, ctor_tm closed; a face's term under the parameters, then ALL the fields, then the dimensions; iota.lhs and rhs OPEN, under the eliminator's shared telescope (the parameters; one motive for each sort; one method for each constructor; each in the declaration's order), then one variable E_s for each sort, in the sorts' order, then the constructor's fields, then its dimensions: np + ns + nc + ns + nf + nd variables in all. E_s stands for sort s's eliminator already applied to the shared telescope, so it takes the indices and the term eliminated (`Iota`'s comment in `data.rs`).

## Vectors
`crates/antt-export/tests/vectors.rs` holds a small text: a level-polymorphic `id` and a use of it at a level; a declared record; ℕ; a structural record type with a record term and a projection; `Vec`, an indexed family with a recursive field; the circle; and a square `D` with a face `i = j`. Two files beside it are pinned by tests to what `antt_text::digest` hashes and the crate writes.

- `tests/vectors.txt`: each message of each of those items, one line per message, four fields with one space between them: the item's name, the message's number (0 or 1), the digest, the message; the last two in hexadecimal. `Vec`'s message has a back-reference.
- `tests/vectors.file.txt`: the whole file of that session (sections 4 and 5), the prelude's items first, in hexadecimal, 64 bytes to a line. Its header's two strings are "a build" and "a test".

The first two, taken apart:

| bytes | what |
|---|---|
| `0e00000000000000` `616e747420646566206966616365` | str "antt def iface" |
| `01000000` | level arity 1 |
| `06` | Pi |
| `05` `0100000000000000` `01000000` `00000000` `0100000000000000` | Type, at the level with constant 1 and one summand, parameter 0 with offset 1: α + 1, saturated |
| `06` | Pi (the codomain) |
| `01` `00000000` | Var 0: A |
| `01` `01000000` | Var 1: A, one binder further in |
| `ff` | the end of the root |

| bytes | what |
|---|---|
| `0d00000000000000` `616e74742064656620626f6479` | str "antt def body" |
| `07` `07` | Lam, Lam |
| `01` `00000000` | Var 0: x |
| `ff` | the end of the root |

## 4. The file
One file per session, but for parts (below). Items stand in the order in which the kernel closed their blocks of terms (`Block::start`, then `Block::end`), the built-in prelude's first. A definition whose terms were all written earlier has an empty block, which begins where the next one does and stands before it. Only a definition's block can be empty, since a data declaration's and a record's derivation always write terms of their own. So several that close empty at one place are definitions, and stand in the order of their kernel ids (`DefId`), the order in which they were prepared. A core file makes none. The elaborator makes some (17 of `lib`'s 496 items, when this was written). An item mentions only items before it (`tests/digests.rs`). An item's NUMBER is its place in that order, from 0.

| | bytes |
|---|---|
| header | str "antt stored items 2"; str which build of AnTT this is (below); str how the session was made, in words; u8 1 if `Globals::trust_report` is clean, with `antt-judge`'s word for the kernel's, else 0; u32 the number of items |
| each item | u8 kind (1 definition, 2 data declaration, 3 record declaration); str name (a data declaration's is its first sort's); u32 number; u8 admission (1 checked, 2 assumed, 3 on trust); then for each digest (a definition: interface, then body; a declaration: its one) the 32 bytes of the digest and the message of section 3 as a `bytes` of section 1 (its u64 length first); then section 5's fields, all together, as one `bytes` |

The file ends with the last item.

**Withheld definitions.** A definition whose body the session was not given has no body digest or message, so `file::write` and `file::write_under` refuse the whole session, returning the definition's name. `lister::list` still lists every item of the session, giving a withheld definition its interface digest alone.

**The build's string.** The command writes the first half of what `antt report` prints as `antt.kernel_build`: `src-` and a hash of what the elaborator and the crates below it, the kernel among them, were built from: their sources, the compiler, the profile, the target and the flags (`crates/antt-elab/build.rs`). So a debug and a release build of one tree write different strings. It does NOT cover `crates/antt-export`'s own sources, nor those of `crates/antt-native`. The words on how the session was made name the step limit and the files, or the library and its source root, as they were spelled on the command line, so two runs write the same bytes only for the same spelling. (The second half of that string is the running executable's own identity, which differs between `antt` and `antt-export` of one build, so it is left out.)

**The prelude.** Every session begins with the kernel's seven built-in definitions: `Prim.Fiber`, `Prim.IsContr`, `Prim.Equiv`, and `hcom:V`, `coe:V/along`, `coe:V/across`, `hcom:composite`. The kernel's own rules use them, whether or not an item's streams name them, and `mentions` does not show that use. The rule for a V type checks its `e` at `Prim.Equiv`. The last four are the right-hand sides of `hcom` and `coe` at V types and of `hcom` at composite types: the evaluator applies their bodies (`docs/kernel/universe.md`, "How the rules are implemented"). `coe` at a composite type is not among them: it is written in the evaluator and is in no file.

**A session that the elaborator made** (section 7's second kind). After the kernel's seven come the items of the elaborator's own prelude, about a hundred today; their names begin with `Prim.` too, as do those of the native extensions' modules, which follow them under `--natives`. No field marks them; in a session of this kind the prefix tells them from the user's, since every later name begins with its library's and no library may be named `Prim`, but a core file may use the prefix. Then come the modules' items, a module after those it imports, so a dependency's before its dependents'. An item's name is its module's whole name, library first (its own name, not the path at which it is mounted), a dot, and the declaration's name (`one.App.Two.two`; a dependency's `far.F.good`); what the elaborator generates beside a declaration (a clause's helper, a derived lemma) is an item like any other. A segment of a name that AnTT made begins with `@`, but for what it derives for a type, which texts write (`Y.ap_c`, a field's projection `R.f`): a definition `f` that is no `abbrev` and stands in no `where` block is three items: the symbol `M.@{f}` (the functions of a `mutual` block share one, `M.@{f,g}`), the body `M.f.@unfolding` and the sealed constant `M.f`. MANY ITEMS ARE MENTIONED BY NOTHING: whatever no other item of the session uses, a library's last results among them (in a math library 8,235 of 17,582 items, in seplogic's session 6,827 of 18,043, measured once). Such names are likely what an outside checker will quote, and a definition's name is among what is believed: no cross-check reaches the name of an item that nothing mentions. The command uses no cache. In a session made through AnTT's cache the items taken from it are on trust: admission 3, and the session is not clean.

**What a name refers to.** The names of definitions, sorts and records are unique in a session among all three. A definition's and a record's name is its item's. A sort's name is found in its data declaration's message; only the first sort's is also the item's. A constructor's name is unique only within its declaration, which is why `Con` and `PathCon` carry the sort's name too. In a session that the elaborator made, a constructor's name is the module's name and its own, with no type between: `one.Nat.suc`.

**Comparing files.** A digest depends on nothing but its message. But do not expect one source's item to have one digest in two files. What a source elaborates to can differ between builds of AnTT.

**A part.** `part::Part` writes, in this format, some items of a session whole, and by name every other item that they mention. Its first string is "antt stored items 2, a part", so a reader of whole sessions refuses it. Numbers are places in the part. The header's words end with section 7's lines `native`, whose items need not be in the part.
- A WHOLE item is written as above. Its admission is 2 if its body's message is "antt def assumed", and else 3, checked or not; the header's byte is 0. So a part vouches for nothing, an assumed definition's type included. Each digest is the SHA-256 of the message beside it, and shows no slip in the encoding. A definition whose body the session was not given is refused, and so is one with no body that the caller does not call an axiom, as a hole. A sealed constant only names the term that it seals (`f.@unfolding`), so a part has the proof only if that item is whole too.
- After a whole item's section 5 fields, in the same `bytes` and under no digest: u32 count and a str for each record of its messages that binds a named variable (tags 3, 6, 7, 31, 32, 33, 35, 36), in the order of the streams; then a `bytes` that is the caller's own. The names may shadow and repeat, and under a back-reference a binder has the name of the first place, so whoever prints has to rename.
- A NAMED item has admission 4, then 32 bytes in the place of its digests and messages, and an empty `bytes` (its length, 0) for section 5's fields. The 32 bytes are the first of its digests: a definition's interface, a declaration's one. The file does not have its type, so a reader has to find the item in another file. The digest covers the item's own type, and not what the names in that type refer to: a session need not hold their bodies. It does not fix the body of an `abbrev` either. So a reader has to link each name to ONE whole item across all files. Of a data declaration only the first sort's name shows.
- The order is that of a walk, depth first, from the whole items by name: each is written after what it mentions, which is taken by name. A named item can stand before a whole one that it mentions in the session. Mentions are in rising order. So the bytes are the same on any number of threads, and whether an item was checked or taken from a cache, of sessions over the same kind of lower files: over carried parts a tactic may find another term than over whole modules.
- The kernel's prelude is there only as far as it is asked for or mentioned, though the kernel's rules use it (above).

**What a session rests on.** It is worth exporting only if it rests on nothing but the kernel's checks and the axioms that its texts declare: made with no cache, no item on trust, no native extension but those that the header's lines name (section 7), and no assumed definition but those axioms. The header's byte says whether the trust report is clean: no item on trust, no native extension, and no assumed definition at all, so it is 0 for a session with an axiom, and a reader then goes by the items' admissions and by those lines. Whether a cache was used the kernel does not know, and only the header's words can say. In a clean session every admission is 1. A sealed constant that the kernel checked is admission 1 too: it is no assumption (`kernel/sealed.md`, "Nothing is assumed"), it has no admission byte of its own, and a reader knows it by its body's message. Admission 2 is a definition admitted by its type alone; its body's message is "antt def assumed". An item on trust (3) may have no body either: to find every assumption, go by the body's message.

**What rests on univalence.** Nothing in the file marks it: V types are part of the theory, so the header's byte says nothing of them. A reader that needs to know, such as a translation into sets, works it out from a file that `antt-export` made from the sources in question: replacing an item leaves its dependents' digests valid. An item rests on V if tag 44, 45 or 46 stands in one of its hashed streams, or in those of an item that it reaches by names, through bodies as well as types. A sealed constant has no body, and the term that it seals is reached through its type (the elaborator names it `f.@unfolding`). An assumed item or a hypothesis can state univalence with no V in sight. A path is not always a proof that can be erased: `coe` computes along a path in a universe, so `transport (ua not_equiv) true` is `false` (`lib/src/Bool.antt`). To reach V is not to need it: a proof of extensionality for propositions holds V, and is true in sets. Measured once, 2 of a math library's 45,809 items held V and 7,832 reached it.

## 5. Beside the messages, under no digest
| | bytes |
|---|---|
| every item | u32 count and the level parameters' names (str each), as many as the level arity; u32 count and the NUMBERS (u32 each) of the other items that its hashed streams name (`mentions`): directly, not through another item; a sort, a constructor or an eliminator counts as its declaration; in no particular order, none twice |
| a data declaration, after that | the parameters, as a telescope; u32 the number of constructors, the message's; then for each constructor, in the message's order, the row below |
| each constructor | its fields, as a telescope; then, after the whole telescope, one kind for each field: u8 0 external, or u8 1 recursive followed by u32 sort, u32 arity and the instance's indices, as terms; then the target's indices, as terms; and then [only if the message gives this constructor dims > 0, all three: u32 count and the dimensions' names (str each), as many as dims; stream(sort_tm) 255; stream(fn_ty) 255] |

A telescope: u32 count, and for each entry str name, stream(type) 255. Terms: u32 count, and for each stream 255.

WHAT THE PARTS ARE, AND THE SCOPE OF EACH ROOT. Write ps for the parameters and x̄ for a constructor's fields.
- Parameter k stands under the k earlier ones. Field i stands under ps and the i earlier fields.
- A recursive field has the type `(ȳ : Ā) → X_sort ps ē`. Its arity is the number of the binders ȳ, which are the first Πs of the field's type. Its instance's indices ē stand under ps, the EARLIER fields, then ȳ; there are as many as that sort has indices.
- The target's indices stand under ps and ALL the fields; there are as many as the constructor's sort has indices.
- `sort_tm` is the constructor's target `X ps ē`, under ps and all the fields. `fn_ty` is `(ps) → (x̄) → (ī : 𝕀) → X ps ē`, closed: the type that the constant `PathCon` is inferred at. Both can be held to the hashed ctor_ty: the family of its ExtBody is `fn_ty`'s target, and is `sort_tm` put under the dimensions.

A data declaration's digest covers what the kernel DERIVED (formation, constructor and eliminator types, computation rules), not this signature. A reader holds the signature to the digest by deriving those types from it and comparing with the hashed streams AS TREES, each of which can be decoded by itself. The derivation is `docs/kernel/signatures.md`, `eliminators.md` and `hits.md`. The two easy ones: ctor_ty is `(ps) → (x̄) → X ps ē`, with X (and PathCon, wherever a derived term holds it) at the declaration's own level parameters, level i being written as constant 0 and the one summand (i, 0); for a constructor with dimensions the target is instead that many Ext over an ExtBody of `X ps ē` and a Sys whose clauses are the message's faces in order, each with a copy of that face's term, `CofEq(Var(nd − 1 − dim), I0 or I1)` or `CofEq(Var(nd − 1 − lo), Var(nd − 1 − hi))`. ctor_tm is `λ ps x̄. Con(x̄)`, or `λ ps x̄. ⟨ī⟩ PathCon ps x̄ ī`. An external field's type names no sort of its own declaration, so a field's kind can be read off its type.

In a session with a native extension, an item that holds a literal mentions the data declaration that the extension is bound to, though no name in its streams shows it.

NOT HERE: the level of each parameter, index and field type and of each derived type. The kernel computes them at admission and keeps none.

## 6. How a node and a place are named
For programs that say something about a part of an item, such as which sort or level a type has there.

A NODE: (item number, root, ordinal). The root is the stream's position among the item's HASHED streams, in the order of section 3 (a definition: 0 the type, 1 the body; a sealed constant: 0 the type; a symbol: 0 `𝔽`, 1 its bound). The ordinal is section 2's. A back-reference names the node it refers to. Section 5's roots are named `s0`, `s1`, … in the order written.

A shared node stands at several PLACES, under different contexts. A PLACE is a node with the path of child positions from its root, counted over the stream's children (a Bind is a step). What is true of a type at one place need not be true at another, so such a program answers for places. This is no corner case: an OPEN node that is shared under another number of binders occurs in each of the four libraries' files that were counted (std 39, cubical 138, a math library 717, seplogic 686 back-references, measured once).

## 7. The command
`antt-export [--step-limit N] [--part] -o OUT (FILE.core.antt… | [--natives] SRC)` makes one session, with no cache, and writes the file. It is given either of two things.
- Core files: it checks them in the order given.
- One directory, SRC: the SOURCE ROOT OF A LIBRARY, as the library's `antt-project.json` names it (`docs/packaging.md`). It elaborates the library from source as `antt check --no-cache` does, together with the modules of its dependencies that its imports reach. Every one of these modules has to be admitted in full, a dependency's too. A project file names one library and may mount others, and the command checks one of them, so it is the library that is named and not the project: a directory that is no library's source root (as a rule the one that holds the project file is none), or the project file itself, is refused, and the message lists the roots.

The session's arena of terms is the size that the `antt` command takes by default, so what `antt check` loads without `--arena-nodes` or `--memory-limit` this can export. It has no flag for either. A core file's session is clean unless the text declares an axiom (`axiom f : T`). A library's never is: it holds the built-in axioms `Prim.Axiom.lem` and `Prim.Axiom.ac`, and a reader sees by the items' mentions whether anything rests on them. A library that declares or rests on an axiom which its project file does not list under `"axioms"` is refused, with status 1; the command has no flag for that. Each axiom is an item of admission 2; of a library the command holds those items to the list that the check itself gives (`antt_elab::session::axioms_of`) and those two, and stops if they differ. A library's declaration with a hole is not admitted, and the command grants no trust.

Without `--natives` it enables no extension. With the flag it enables those that the project file names, as `antt check` does. Their modules are items like any other, so a reader can compute from the clauses what an extension answered; the head of each extension's file in `crates/antt-native/src` says how a literal's payload is written. An item that rests on such an answer has admission 1 all the same: only the header's lines show it.

Of every library, with the flag or without, the header's words go on in lines, which are under no digest and are believed:
- `native NAME` for each extension that is enabled, and after it `native NAME type SORT` for the data type that its literals inhabit and `native NAME operation ITEM` for each definition that it computes;
- `unfoldable ITEM` for each sealed constant that is marked so where it is declared, and for each `pub unfolding K = …`, whose item is a symbol, in the order of their names. The elaborator lets another module unfold such a constant where each `pub from` line on the way is marked too (`elaborator/s4-bidirectional-rules.md` §4.14), and such a constant can open others, so a reader follows the bounds of the listed constants' symbols. Any other constant is unfolded in its own module and those below alone. The kernel does not hold the mark: to it any item may assume a seal's symbol.

Under `--part` the file is a part (section 4) with every item whole. The caller's bytes are then the marks of a library's signatures: of a definition's or a record's, or of each sort's and then each constructor's (without the parameters), u32 count and a byte for each leading binder, 0 explicit, 1 implicit, 2 an instance. They are empty where no binder of the item is marked, and for the items that the elaborator makes (`@unfolding`, `@where`).

OUT is written whole or not at all: the bytes go to a new file `OUT.partial`, which is then moved onto OUT.

THE COMMAND REPLACES NOTHING BUT ITS OWN OUTPUT. Each of the two names has to be free, or that of a regular file that begins as an export does (it looks at the first 26 bytes); such an OUT is replaced, and such an `OUT.partial`, which an interrupted run may have left, is removed. Anything else that stands there is refused before anything is read, and again if it has come to stand there by the time of writing, with status 2: any other file, an empty one too; a symbolic link, wherever it leads; a directory. (A hard link is judged as the file it is.) Nothing that AnTT takes as a source begins as an export does: it refuses the first byte in a text, and it takes nothing from a file that is no text. So the command cannot write over a source, by whatever road it comes to read it (a core file, a module, a project file, what a link leads to), nor over anything else of the user's. Nor may OUT be named as a project file is; nor, when a library is given, may either name stand under SRC or under the source root of any library that the project file mounts: so that no new file is put where AnTT would read it.

If a file is refused, or the library or a module that it imports is not admitted in full, nothing is written, and an OUT that was there before stays as it was: go by the exit status.

| exit status | |
|---|---|
| 0 | OUT is written |
| 1 | refused: a file was refused, and the message says which, and why; or the library, or a module that it imports, is not admitted in full: the message gives the `antt check` that shows the errors, and names the first ten modules |
| 2 | called incorrectly: the command line, something at OUT or `OUT.partial` that is no export, a file that cannot be read or written, a directory that is no library's source root, a library with no module, a project file that enables a native extension where `--natives` is not given, `--natives` beside core files |
| 3 | could not tell: nothing is refused, and a limit was met: the step limit, the stack or what a task may hold, in a file or in a module; no address space for the working thread's stack (1 GiB) or for the session's arena; an arena that the sources fill. Or only a bug in AnTT rejected anything |
| any other | the command broke |
