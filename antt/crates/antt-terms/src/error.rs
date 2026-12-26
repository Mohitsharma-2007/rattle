// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Kernel errors. The *kind* is an enum and is what fixtures pin (`fixtures/README.md`); what an
//! error says is prose for people and is never matched on.

use crate::Globals;
use std::fmt;

/// What went wrong, coarsely. Reject fixtures name one of these; adding a kind is cheap,
/// renaming one edits every fixture that names it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ErrorKind {
    /// A `?m` reached a door (`docs/kernel/interface.md`).
    MetaInKernel,
    /// A de Bruijn index points past the context.
    UnboundVariable,
    /// A `DefId` names no admitted definition.
    UnknownDefinition,
    /// `c{ℓ̄}` with the wrong number of level arguments.
    LevelArity,
    /// A level mentions a parameter the enclosing definition does not have.
    LevelScope,
    /// A level written in a term is beyond the kernel's input bound (`Level::INPUT_MAX`, 2²⁴).
    LevelTooLarge,
    /// A definition with this name already exists.
    DuplicateDefinition,
    /// Something used as a type does not have type `Type ℓ`.
    ExpectedType,
    /// The head of an application does not have a Π type, or a λ is checked against a non-Π.
    ExpectedFunction,
    /// A projection from something whose type is not a record type, or a record literal
    /// checked against a non-record type.
    ExpectedRecord,
    /// A record type with a repeated field name.
    InvalidRecordType,
    /// A record literal's fields do not match the record type's: different names, order or
    /// count.
    FieldMismatch,
    /// Projection of a field the record type does not have.
    UnknownField,
    /// The term's form gives no type to infer (a λ or record literal in inferring position):
    /// ascribe it with `the`.
    CannotInfer,
    /// The inferred and expected types are not convertible.
    TypeMismatch,

    // ---- data types ----
    /// A feature of the design the kernel does not implement yet: refused, never approximated.
    /// (The front ends produce it, for surface forms to come, and a door of a session with no kernel behind it.)
    NotYetSupported,
    /// A data signature violates R1–R6 or its shape rules (empty, dangling sort reference, a
    /// field type outside the sort's universe, …); the message says which.
    InvalidSignature,
    /// A `DataId`/sort/constructor handle that does not exist in this `Globals`.
    UnknownData,
    /// A constructor is checked against a type that is not its sort applied to its parameters
    /// and indices; or the line of an `fcoe`/`tcoe` is not an indexed data sort (at its
    /// parameters and indices / at exactly its parameters).
    ExpectedDataType,
    /// A constructor is applied to the wrong number of fields.
    ConstructorArity,
    /// A constructor is checked against its sort at indices other than the ones its fields
    /// determine (`vnil ⇐ Vec A (suc n)`): the target's index terms, instantiated, are not
    /// convertible with the type's.
    /// Also: a `tcoe`'s index tuple has more or fewer components than the sort's telescope.
    IndexMismatch,
    /// A native literal of an extension this session
    /// has not enabled or whose sort it has not bound, or whose payload is not canonical.
    InvalidLiteral,
    /// An invariant was found broken, or a kernel refused with a kind that has no name here.
    /// Nothing is published. Of an item given to a door this is a bug,
    /// unless an item admitted on trust is ill-typed ([`crate::trust::Admission::Trusted`]). A Rust
    /// caller can bring it about by misuse: for one, a native binding made twice
    /// ([`crate::Globals::bind_native_op`]).
    Internal,

    // ---- resources ----
    /// Checking this one item met a limit (`store::Resource` says which). A clean refusal of
    /// the item in place of the process being killed; nothing is published. Raising the limit
    /// may admit it — the one error kind that does not mean the input is wrong.
    ResourceLimit,

    // ---- the cubical fragment ----
    /// A dimension term where a term of another sort is expected, or the reverse; an interval or
    /// cofibration variable used as a term.
    ExpectedDimension,
    /// A cofibration term where something else is expected, or the reverse.
    ExpectedCofibration,
    /// `coe`/`hcom` at something that is not a Kan type (a pretype).
    NotKan,
    /// A path abstraction, `in_s`, system component or tube whose boundary does not agree with
    /// what the type or the cap prescribes (incl. tubes disagreeing on an overlap).
    BoundaryMismatch,
    /// `e @ r̄` on, or `⟨i⟩ t` against, something that is not an extension type (path types are
    /// the unary instance) — or one of another arity.
    ExpectedPath,
    /// An extension type whose boundary cofibration mentions an interval variable other than the
    /// dimensions it binds, or a cofibration variable: such a type would not be Kan
    /// (`docs/kernel/extension-types.md` §1).
    ExtBoundaryScope,
    /// The type data that a `vin` or a `box` carries differ from what the type that it is checked against prescribes.
    AnnotationMismatch,
    /// A split `[φ₁ ↦ … | …]` whose disjunction the context does not entail, or `*` passed
    /// where `[φ]` is expected and `φ` does not hold.
    CofibrationNotEntailed,
    /// Text of another class than its place asks for: `𝕀` or a dimension where a term is asked, a
    /// term where a dimension or a cofibration is asked, a pretype by its shape where a term is
    /// asked (`docs/kernel/raw-terms.md`). The walk's, so it is met before anything is typed.
    IllSorted,
    /// A sealed constant whose type is not `A [ψ ↦ u]` with `ψ` a conjunction of proposition
    /// symbols (`docs/kernel/sealed.md`).
    InvalidSeal,
    /// A `vin`/`vproj` whose type is not a V type at the stated dimension.
    ExpectedVType,
    /// A `box`/`cap` whose type is not a formal composite type at the stated dimensions.
    ExpectedComposite,
}

impl ErrorKind {
    /// The kind of this name, if there is one.
    pub(crate) fn named(name: &str) -> Option<ErrorKind> {
        use ErrorKind::*;
        let all = [
            MetaInKernel,
            UnboundVariable,
            UnknownDefinition,
            LevelArity,
            LevelScope,
            LevelTooLarge,
            DuplicateDefinition,
            ExpectedType,
            ExpectedFunction,
            ExpectedRecord,
            InvalidRecordType,
            FieldMismatch,
            UnknownField,
            CannotInfer,
            TypeMismatch,
            NotYetSupported,
            InvalidSignature,
            UnknownData,
            ExpectedDataType,
            ConstructorArity,
            IndexMismatch,
            InvalidLiteral,
            Internal,
            ResourceLimit,
            ExpectedDimension,
            ExpectedCofibration,
            NotKan,
            BoundaryMismatch,
            ExpectedPath,
            ExtBoundaryScope,
            AnnotationMismatch,
            CofibrationNotEntailed,
            IllSorted,
            InvalidSeal,
            ExpectedVType,
            ExpectedComposite,
        ];
        all.into_iter().find(|it| format!("{it:?}") == name)
    }
}

/// A kernel error: a kind, what it says, and the offending subterm when there is
/// one (a front end that remembers where each term came from can point at the source).
#[derive(Clone, Debug)]
pub struct Error {
    pub kind: ErrorKind,
    pub term: Option<crate::syntax::TmId>,
    /// For a [`ErrorKind::ResourceLimit`], where it is known: which limit was met.
    pub limit: Option<crate::store::Resource>,
    /// [`Error::parts`]. (Behind one pointer: every function that can refuse keeps room for an `Error` in its stack
    /// frame.)
    pub(crate) said: Box<Said>,
}

/// One part of what a refusal says.
#[derive(Clone, Debug)]
pub enum Part {
    Words(String),
    Term(Shown),
    /// The limit that was met, with its figures. The kernel has no sentence for it.
    Limit(crate::store::ResourceLimitExceeded),
}

/// A term that a refusal shows, with what it takes to print it. The kernel prints none.
#[derive(Clone, Debug)]
pub struct Shown {
    pub(crate) term: crate::syntax::TmId,
    pub(crate) names: Vec<crate::syntax::Name>,
    pub(crate) level_names: Vec<std::sync::Arc<str>>,
    /// a share of the session's token: while the refusal is kept no later session can get the same id, so
    /// `Showing::of` can tell a refusal's session
    pub(crate) session: crate::value::SessionToken,
}

impl Shown {
    /// The term: a handle into the arena of the session that made the part. A scratch handle is good until its arena is
    /// emptied or its region closed, and is refused with a panic afterward. Any other handle lasts as long as the session.
    pub fn term(&self) -> crate::syntax::TmId {
        self.term
    }

    /// The names of the variables in scope where the term stands, outermost first.
    pub fn names(&self) -> &[crate::syntax::Name] {
        &self.names
    }

    /// The names of the level parameters in scope there.
    pub fn level_names(&self) -> &[std::sync::Arc<str>] {
        &self.level_names
    }
}

impl Globals {
    /// A term of this session for a refusal to show ([`Error::worded`]), under those variables and level parameters.
    pub fn shown(
        &self,
        term: crate::syntax::TmId,
        names: Vec<crate::syntax::Name>,
        level_names: Vec<std::sync::Arc<str>>,
    ) -> Part {
        Part::Term(Shown {
            term,
            names,
            level_names,
            session: self.view().token.clone(),
        })
    }
}

/// What a refusal says, in order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Said {
    /// [`Error::is_unworded`]
    unworded: bool,
    parts: Vec<Part>,
    /// [`Error::seen_with`]
    pub(crate) own: Option<std::sync::Arc<Own>>,
    /// [`Error::reads`]
    reads: crate::trace::Trace,
}

/// What the check of a data declaration had in view of the declaration itself. Once the declaration is refused
/// nothing else holds it, and the refusal's terms may name its sorts and constructors.
#[derive(Debug)]
pub(crate) struct Own {
    pub(crate) id: crate::syntax::DataId,
    pub(crate) cons: Vec<crate::data::ConSig>,
    /// the derived declaration, from the moment the check had it in view
    pub(crate) decl: Option<crate::data::DataDecl>,
}

impl From<Part> for Said {
    fn from(part: Part) -> Said {
        Said {
            parts: vec![part],
            ..Said::default()
        }
    }
}

impl From<Shown> for Said {
    fn from(term: Shown) -> Said {
        Part::Term(term).into()
    }
}

impl From<String> for Said {
    fn from(words: String) -> Said {
        Part::Words(words).into()
    }
}

impl From<&str> for Said {
    fn from(words: &str) -> Said {
        words.to_string().into()
    }
}

impl Said {
    /// This, then `more`.
    pub(crate) fn then(mut self, more: impl Into<Said>) -> Said {
        self.parts.extend(more.into().parts);
        self
    }
}

/// What the pieces given say, in order: each is words or a shown term.
macro_rules! words {
    ($($piece:expr),+ $(,)?) => {
        $crate::error::Said::default()$(.then($piece))+
    };
}
pub(crate) use words;

impl Error {
    /// An error that says `words` and shows no term.
    #[cold]
    #[inline(never)]
    pub fn new(kind: ErrorKind, words: impl Into<String>) -> Error {
        Error::saying(kind, words.into())
    }

    /// [`Error::new`] of what may show terms.
    #[cold]
    #[inline(never)]
    pub(crate) fn saying(kind: ErrorKind, said: impl Into<Said>) -> Error {
        Error {
            kind,
            term: None,
            limit: None,
            said: Box::new(said.into()),
        }
    }

    /// The same, marked [`Error::is_unworded`].
    pub(crate) fn for_now(mut self) -> Error {
        self.said.unworded = true;
        self
    }

    /// If this is unworded, what `find` finds in its place, with this one's reads, and unworded too.
    pub(crate) fn or_for_now(self, find: impl FnOnce() -> Option<Error>) -> Error {
        match self.is_unworded().then(find).flatten() {
            Some(found) => found.for_now().having_read(self.said.reads),
            None => self,
        }
    }

    /// It comes of a kernel's no, which gives a kind alone, and nobody has typed the refused terms to say where and why.
    pub fn is_unworded(&self) -> bool {
        self.said.unworded
    }

    /// The same error with `words` put before what it says.
    #[cold]
    #[inline(never)]
    pub(crate) fn after(mut self, words: String) -> Error {
        self.said.parts.insert(0, Part::Words(words));
        self
    }

    /// The same error with `words` put after what it says.
    pub(crate) fn and(mut self, words: Option<String>) -> Error {
        self.said.parts.extend(words.map(Part::Words));
        self
    }

    /// The same error, of a task that has read `reads`.
    pub(crate) fn having_read(mut self, reads: crate::trace::Trace) -> Error {
        self.said.reads = reads;
        self
    }

    /// What it says, in order: words, and the terms that it shows, which whoever gets the refusal prints
    /// ([`crate::published::Showing`]).
    pub fn parts(&self) -> &[Part] {
        &self.said.parts
    }

    /// What the task that ended in this error had read, be it a refused check or a task that a limit stopped. Empty if no task ended in it, or a scope pass, which keeps no reads.
    pub fn reads(&self) -> &crate::trace::Trace {
        &self.said.reads
    }

    /// The same error, of a check that had `own` in view ([`crate::published::Showing::of`]).
    #[cold]
    #[inline(never)]
    pub(crate) fn seen_with(mut self, own: Own) -> Error {
        // (words alone name nothing that a printer looks up)
        if (self.parts().iter()).any(|part| matches!(part, Part::Term(_))) {
            self.said.own = Some(std::sync::Arc::new(own));
        }
        self
    }

    /// The same refusal, of the same reads, as `parts` say it, located at `at`.
    #[cold]
    pub fn worded(mut self, parts: Vec<Part>, at: Option<crate::syntax::TmId>) -> Error {
        (self.said.parts, self.said.unworded, self.term) = (parts, false, at);
        self
    }

    /// `found`, which says what is wrong, in place of this refusal, of the reads of both: this
    /// refusal's reads first, which were read first, then those of `found` that they lack
    /// ([`crate::trace::Trace::then`]).
    #[cold]
    pub fn as_found(self, mut found: Error) -> Error {
        found.said.reads = self.said.reads.then(std::mem::take(&mut found.said.reads));
        found
    }

    /// The same error, located at subterm `t`.
    pub(crate) fn at(mut self, t: crate::syntax::TmId) -> Error {
        self.term = Some(t);
        self
    }
}

/// The kind and the words, with `<term>` where a term is shown and a limit as its `Debug` writes it: for a log or a
/// panic's message. A front end prints the terms and puts the limit into words ([`Error::parts`]).
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: ", self.kind)?;
        self.parts().iter().try_for_each(|part| match part {
            Part::Words(words) => f.write_str(words),
            Part::Term(_) => f.write_str("<term>"),
            Part::Limit(limit) => write!(f, "{limit:?}"),
        })
    }
}

impl std::error::Error for Error {}
