// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! `NotYetSupported`: a form that the elaborator does not translate yet. Each finding has a TODO that says what is left to build.
//! A form that antt refuses by design belongs in [`super::unsupported`].
// The TODOs below name pages of known faults.

use super::clauses::FirstOpen;
use super::matches::{Bar, Barred, ComparedAt, CubeOrigin, Cut, Entry, FaceKind, Of};
use super::{NamedItem, NotYet, ShownTerm, Worded, Wording, matches_words};

shaped! {
/// What is found.
pub enum Finding in NotYetSupported {
    // TODO: join what the readings gave
    /// antt reads a type more than once, and a tactic's call in it gave two terms.
    CallInATypeGivesTwoTerms = "call-in-a-type-gives-two-terms" { tactic: NamedItem },
    // TODO: bind it in each signature of the block
    /// A parameter that a block of declarations shares (in antt's text, of `mod _`) is the proofs of a cofibration.
    CofibrationParameterOfABlock = "cofibration-parameter-of-a-block" {
        /// it is written `[φ]`; else its type came out as the proofs of a cofibration
        written_so: bool,
    },
    // TODO: give `in_s` and `out_s` their rules, or take them out of the grammar
    /// `in_s` or `out_s` is written.
    InSOrOutSWritten = "ins-or-outs-written" {
        /// it is `in_s`; else `out_s`
        ins: bool,
    },
    // TODO: compile such a call to its induction hypothesis
    /// A recursive call stands in a function whose clauses leave to the body an argument that cannot be bound again (it stands at a pretype, or is a dimension that is kept): the call is a function of
    /// that argument, and the induction hypothesis is not (the matches specification, 11.8, 15.6). The error's place is the call.
    MatchCallBesideADimensionOrAnArgumentAtAPretype = "match-call-beside-a-dimension-or-an-argument-at-a-pretype" {
        of: Box<Of>,
        /// the dimension, or the argument at a pretype, that the clauses leave to the body
        entry: Box<Entry>,
    },
    /// A function of a `mutual` block has an argument that cannot be bound again, and that the block cannot bind once for all its functions (the matches specification, 11.9).
    MatchMutualFunctionHasADimensionOrAnArgumentAtAPretype = "match-mutual-function-has-a-dimension-or-an-argument-at-a-pretype" {
        of: Box<Of>,
        /// the functions of the block
        members: Vec<NamedItem>,
        /// their recursion variables
        variables: Vec<Entry>,
        /// the dimension, or the argument at a pretype
        entry: Box<Entry>,
    },
    // TODO: split the block wherever no cycle of calls joins its functions
    /// A function of a `mutual` block has no argument on which it could recurse, whatever the block's calls do; and every function of a block recurses on one of its arguments (the matches
    /// specification, 11.9.2). The error's place is that function's name.
    MatchMutualFunctionHasNoArgumentToRecurseOn = "match-mutual-function-has-no-argument-to-recurse-on" {
        of: Box<Of>,
        /// the function
        function: NamedItem,
        /// the arguments at which some clause of it writes a constructor, each with why it cannot recurse there; none: no clause writes a constructor
        barred: Vec<Barred>,
        /// a clause of it calls another function of the block
        calls: bool,
        /// a clause of another function of the block calls it
        called: bool,
        /// if it never calls a function that calls it: the cut that puts it first
        parted: Option<Box<Cut>>,
    },
    // TODO: split the block wherever no cycle of calls joins its functions
    /// The types on which the functions of a `mutual` block recurse stand at different universe levels (the matches specification, 11.9).
    MatchMutualFunctionsDifferInLevelArguments = "match-mutual-functions-differ-in-level-arguments" {
        of: Box<Of>,
        /// the functions of the block
        members: Vec<NamedItem>,
        /// their recursion variables
        variables: Vec<Entry>,
    },
    // TODO: split the block wherever no cycle of calls joins its functions
    /// The types on which the functions of a `mutual` block recurse have different parameters (the matches specification, 11.9).
    MatchMutualFunctionsDifferInParameters = "match-mutual-functions-differ-in-parameters" {
        of: Box<Of>,
        /// the functions of the block
        members: Vec<NamedItem>,
        /// their recursion variables
        variables: Vec<Entry>,
        /// a parameter in one function's type, and the same in another's
        compared: Box<ComparedAt>,
        /// a cut that parts the two, if there is one
        parted: Option<Box<Cut>>,
    },
    /// A parameter of the type on which the functions of a `mutual` block recurse is not given alike in all of them, or depends on an argument that the block cannot bind once for all (the
    /// matches specification, 11.9).
    MatchMutualFunctionsDifferInTheKindOfAParameter = "match-mutual-functions-differ-in-the-kind-of-a-parameter" {
        of: Box<Of>,
        /// the functions of the block
        members: Vec<NamedItem>,
        /// their recursion variables
        variables: Vec<Entry>,
        /// which parameter, from 1
        position: u32,
        /// In some function it depends on an argument that antt does not find in it, as under a function that is bound outside the block.
        cannot_be_shared: bool,
    },
    // TODO: split the block wherever no cycle of calls joins its functions
    /// The arguments on which the functions of a `mutual` block recurse are not of one type, nor of types that are declared in one `mutual` block (the matches specification, 11.9). The error's
    /// place is the name of the first function that recurses on another type than the block's first function does.
    MatchMutualFunctionsRecurseOnUnrelatedTypes = "match-mutual-functions-recurse-on-unrelated-types" {
        of: Box<Of>,
        /// the functions of the block
        members: Vec<NamedItem>,
        /// their recursion variables
        variables: Vec<Entry>,
        /// a cut that parts that function from the first, if there is one
        parted: Option<Box<Cut>>,
    },
    // TODO: compile clauses beside a hypothesis
    /// A hypothesis `[φ]` is among the arguments that a match would take as its own, whether or not its face can hold, and whether or not the match takes anything apart (the matches
    /// specification, 3.8, 15.6).
    MatchProofAmongTheArguments = "match-proof-among-the-arguments" { of: Box<Of> },
    /// An argument is matched on after a dimension one of whose faces is no earlier constructor's value (it is a recursive field, a composition, a coercion, or the result type's own boundary), and
    /// it can be matched on neither before the dimension nor inside the dimension's type (the matches specification, 14.4).
    MatchSplitInsideACube = "match-split-inside-a-cube" {
        of: Box<Of>,
        /// the argument that is matched on
        matched: Box<Entry>,
        /// what brought the dimension in
        cube: CubeOrigin,
        /// the face, as a cofibration
        face: ShownTerm,
        /// what the value on that face is
        kind: FaceKind,
    },
    // TODO: keep such a variable within reach of the term that waits
    /// A term whose check waited mentions a variable that was left behind where it began to wait. (No text is known to reach it.)
    MentionsAnArgumentNotShared = "mentions-an-argument-not-shared" { argument: NamedItem },
    // TODO: derive `NoConfusion` and its helpers over general indices, and the two `by_fields` under premises on the index types
    /// `NoConfusion`, `no_confusion`, `diag`, `set_by_fields`, `discrete_by_fields`, a congruence or a tail helper of an indexed family is named.
    NoConfusionNotDerivedForAnIndexedFamily = "no-confusion-not-derived-for-an-indexed-family" { sort: NamedItem },
    // TODO: derive what holds there: the congruences, and all of it for a type with no path constructor of its own
    /// A derived definition of a sort is named, and the sort's signature is of a shape for which nothing is derived, or its host asked for nothing.
    NothingIsDerivedForTheSort = "nothing-is-derived-for-the-sort" { sort: NamedItem, why: NotYet },
    // TODO: join what the readings make
    /// A text in which something is open would be read again, and holds what each reading would make anew. The error's place is that.
    ReadAgainWhileOpen = "read-again-while-something-is-open" {
        holds: Box<MadeAnew>,
        open: Box<FirstOpen>,
        decided_by: NotYet,
        again: ReadAgain,
    },
    // TODO: lift the form in a block's parameters
    /// An `unfold … in` stands where none can be lifted: in the parameters of a `mod _` block, or in the value of a front end's `open` that defines nothing, which no text reaches.
    UnfoldInOutsideADefinition = "unfold-in-outside-a-definition",
    // TODO: lift the form once, for all readings
    /// antt reads the text of an `unfold … in` more than once in one task, and cannot make the constants of the readings agree.
    UnfoldInReadMoreThanOnce = "unfold-in-read-more-than-once",
    // TODO: compute such a part away
    /// What antt inferred in an `unfold … in` names a variable that neither the form's text nor its type needs.
    UnfoldInTakesAnIdleVariable = "unfold-in-takes-an-idle-variable" { variable: NamedItem },
    // TODO: lift the form over a call whose blank is read by what is forced, and over one that the type of a variable around it names
    /// An `unfold … in` uses the result of a recursive call over which it cannot be lifted: the argument that gets smaller names a
    /// variable that is bound inside the form, or fits the call only there, or the call is not served where the form is lifted, or the type of a variable around the form names it.
    UnfoldInUsesARecursiveCall = "unfold-in-uses-a-recursive-call",
}
}

shaped! {
/// What each reading of a text makes for itself.
pub enum MadeAnew {
    /// a tactic's call
    ACall { tactic: NamedItem },
    /// an `unfold … in`
    AForm,
    /// the type of a constructor; none: it is short of arguments, or a section
    ATypeOf { constructor: Option<NamedItem> },
}
}

shaped! {
/// Why a text is read more than once.
pub enum ReadAgain {
    /// names share it, as in `(x y : A)`
    ForEachName,
    /// constructors share it
    ForEachConstructor,
    /// it stands in the parameters of a block
    ForEachDeclaration,
    /// it stands under `φ ∨ ψ`
    OnEachSide,
    /// a name or `_` on the left covers several cases
    InEachCase,
}
}

impl Worded for Finding {
    fn word(&self, to: &mut Wording) {
        match self {
            Finding::CallInATypeGivesTwoTerms { tactic } => {
                to.words("antt reads this type more than once (for each name of `(x y : A)`, each side of `φ ∨ ψ`, each tube of a `com`, each constructor or case that shares it), and this call of `")
                    .name(tactic)
                    .words("` gave two different terms")
                    .advice()
                    .words("write the term yourself, or define it apart and use its name here");
            }
            Finding::CofibrationParameterOfABlock { .. } => {
                to.words("a cofibration hypothesis `[φ]` cannot be a parameter that a block of declarations shares (in antt's text, of `mod _`)")
                    .advice()
                    .words("state it in each signature that needs it");
            }
            Finding::InSOrOutSWritten { .. } => {
                to.words("`in_s`/`out_s` are inserted where a cubical subtype meets its base; writing them is not supported");
            }
            Finding::MatchMutualFunctionsRecurseOnUnrelatedTypes {
                members, parted, ..
            } => {
                to.words("the functions `")
                    .list(members, "`, `", |to, m| {
                        to.name(m);
                    })
                    .words("` cannot be compiled together: ");
                to.words("the arguments on which they recurse are not of one type, nor of types declared in one `mutual` block")
                    .advice();
                if let Some(cut) = parted {
                    matches_words::cut_the_block_since(to, cut);
                    to.words("; or ");
                }
                to.words("let every function of the block recurse on one type, or on types of one `mutual` block");
            }
            Finding::MatchMutualFunctionsDifferInParameters {
                members,
                compared,
                parted,
                ..
            } => {
                to.words("the functions `")
                    .list(members, "`, `", |to, m| {
                        to.name(m);
                    })
                    .words("` cannot be compiled together: ");
                to.words("the types on which they recurse have different parameters, ")
                    .clause(&**compared)
                    .clause(&compared.reason)
                    .advice();
                if let Some(cut) = parted {
                    matches_words::cut_the_block_since(to, cut);
                    to.words("; or ");
                }
                to.words(
                    "give the types on which the block's functions recurse the same parameters",
                );
            }
            Finding::MatchMutualFunctionsDifferInLevelArguments { members, .. } => {
                to.words("the functions `")
                    .list(members, "`, `", |to, m| {
                        to.name(m);
                    })
                    .words("` cannot be compiled together: ");
                to.words("the types on which they recurse stand at different universe levels")
                    .advice()
                    .words("declare the functions in two blocks");
            }
            Finding::MatchMutualFunctionsDifferInTheKindOfAParameter {
                members,
                position,
                cannot_be_shared,
                ..
            } => {
                to.words("the functions `")
                    .list(members, "`, `", |to, m| {
                        to.name(m);
                    })
                    .words("` cannot be compiled together: ");
                to.words("parameter ").number(u64::from(*position));
                if *cannot_be_shared {
                    to.words(" of the type on which they recurse depends on an argument in a way that antt cannot follow from one function to the next")
                        .advice()
                        .words("declare the arguments on which that parameter depends as a module's parameters: `mod _ (…) where` around the `mutual` block");
                    return;
                }
                to.words(" of the type on which they recurse does not depend on their arguments in the same way in all of them")
                    .advice()
                    .words("give parameter ")
                    .number(u64::from(*position))
                    .words(" of the recursion's type in the same way in every function of the block, or declare the functions in two blocks");
            }
            Finding::MatchMutualFunctionHasADimensionOrAnArgumentAtAPretype {
                members,
                entry,
                ..
            } => {
                to.words("the functions `")
                    .list(members, "`, `", |to, m| {
                        to.name(m);
                    })
                    .words("` cannot be compiled together: ");
                to.clause(&**entry)
                    .words(" is an argument of one of them that cannot be bound again (it stands at a pretype, or is a dimension that has a face or stands before such an argument), so all of them must take it alike: on the left of the `=`, in the same order among such arguments, at a type that depends on no argument which a call could change")
                    .advice()
                    // (all at once: with the one alone moved, the next such argument draws the same refusal)
                    .words("declare ")
                    .clause(&**entry)
                    .words(" as a module's parameter, and with it every other argument that is a dimension or stands at a pretype");
            }
            Finding::MatchMutualFunctionHasNoArgumentToRecurseOn {
                function,
                barred,
                calls,
                called,
                parted,
                ..
            } => {
                to.words("`")
                    .name(function)
                    .words("` stands in a `mutual` block, each of whose functions recurses on one of its arguments, and it has none to recurse on: ");
                if barred.is_empty() {
                    to.words("no clause of it matches an argument on a constructor");
                }
                to.list(barred, "; ", |to, at| {
                    matches_words::cannot_recurse_on(to, function, at.argument, &at.bar);
                });
                to.advice();
                match (barred.first(), called, calls) {
                    (Some(at), ..) => {
                        matches_words::so_that_it_can_recurse_on(
                            to,
                            function,
                            at.argument,
                            &at.bar,
                        );
                        if matches!(at.bar, Bar::NoDataType) {
                            to.words(", or declare `")
                                .name(function)
                                .words("` outside the block");
                        }
                    }
                    (None, false, _) => {
                        to.words("declare `")
                            .name(function)
                            .words("` after the block");
                    }
                    (None, true, false) => {
                        to.words("declare `")
                            .name(function)
                            .words("` before the block");
                    }
                    (None, true, true) if let Some(cut) = parted => {
                        matches_words::cut_the_block(to, cut, false);
                    }
                    (None, true, true) => {
                        to.words("write the body of `")
                            .name(function)
                            .words("` in place of the calls of it in the block's other functions, and declare it after the block");
                    }
                }
            }
            Finding::MatchProofAmongTheArguments { .. } => {
                to.words("a match cannot take a hypothesis `[φ]` among its arguments yet")
                    .advice()
                    .words("take the arguments by names alone, in one clause (the hypothesis itself takes no pattern), and match in its body, by `elim` or in a helper under `where`");
                matches_words::or_the_body_under_a_let(to);
            }
            Finding::MatchCallBesideADimensionOrAnArgumentAtAPretype { entry, .. } => {
                to.words("this recursive call cannot be served yet: the clauses leave ")
                    .clause(&**entry)
                    .words(" to the body, where it cannot be bound again (it stands at a pretype, or is a dimension that is kept), so the call is a function of it and the induction hypothesis is not")
                    .advice()
                    // (All at once: with the one alone on the left, the next that the body binds draws the same refusal, and under a name that antt makes up where the signature has none.)
                    .words("take ")
                    .clause(&**entry)
                    .words(", and every argument after it that the body binds, on the left of the `=`, as pattern variables (a hypothesis `[φ]` cannot be taken so)");
            }
            Finding::MatchSplitInsideACube {
                matched,
                face,
                kind,
                ..
            } => {
                to.clause(&**matched)
                    .words(" is matched after a dimension whose face `")
                    .term(face)
                    .words("` is no earlier constructor's value");
                to.words(match kind {
                    FaceKind::Hypothesis => " (it is a recursive field)",
                    FaceKind::Composite => " (it is a composition)",
                    FaceKind::Coercion => " (it is a coercion)",
                    FaceKind::Goal => " (it is the result type's own boundary)",
                });
                to.words(": antt matches such an argument before the dimension, and cannot here, since its type depends on the dimension, or on an argument that must stay after it; after the dimension it cannot yet match one whose type has an index or a path constructor or depends on an argument between the two, nor match further beneath a recursive call")
                    .advice_that_may_not_bear()
                    .words("declare ")
                    .clause(&**matched)
                    .words(" before the argument that brings the dimension in");
            }
            Finding::MentionsAnArgumentNotShared { argument } => {
                to.words("antt put off the check of this term, and the term mentions `")
                    .name(argument)
                    .words("`, which antt could not keep within reach meanwhile");
            }
            Finding::NoConfusionNotDerivedForAnIndexedFamily { sort } => {
                to.words("`")
                    .name(sort)
                    .words("` is an indexed family, or declared together with one, for which `NoConfusion`, `no_confusion`, `diag`, `set_by_fields`, `discrete_by_fields`, the `ap_c` congruences and their `tail_c_d` helpers are not derived (they would need K-free unification over general indices) — only its course-of-values memo `Below`, `below`, `rec_below` is");
            }
            Finding::NothingIsDerivedForTheSort { sort, why } => {
                to.words("`")
                    .name(sort)
                    .words("` ")
                    .not_yet(why)
                    .words(", so this name stands for nothing");
            }
            Finding::UnfoldInOutsideADefinition => {
                to.words("`unfold … in` is not supported here yet: it cannot stand in the parameters of a `mod _` block")
                    .advice()
                    .words("define what you need in a definition of its own, with the `unfold … in` there, and use its name here");
            }
            Finding::ReadAgainWhileOpen {
                holds,
                open,
                decided_by,
                again,
            } => {
                let (each, apart) = match again {
                    ReadAgain::ForEachName => (
                        "for each name that shares it",
                        "give each name a binder of its own, `(x : A) (y : A)`",
                    ),
                    ReadAgain::ForEachConstructor => (
                        "for each constructor that shares it",
                        "give each constructor a line of its own",
                    ),
                    ReadAgain::ForEachDeclaration => (
                        "for each declaration of the block",
                        "move it into the signatures that need it",
                    ),
                    ReadAgain::OnEachSide => (
                        "on each side of `φ ∨ ψ`",
                        "move the text into a definition of its own and use that name here",
                    ),
                    ReadAgain::InEachCase => (
                        "in each case that the clause covers",
                        "write a clause for each case",
                    ),
                };
                to.words("antt reads this text ")
                    .words(each)
                    .words(", and would ");
                match &**holds {
                    MadeAnew::ACall { tactic } => {
                        to.words("make this call of `").name(tactic).words("`")
                    }
                    MadeAnew::AForm => to.words("make this `unfold … in`"),
                    MadeAnew::ATypeOf {
                        constructor: Some(it),
                    } => to.words("find the type of this `").name(it).words("`"),
                    MadeAnew::ATypeOf { constructor: None } => {
                        to.words("find the type of this term")
                    }
                };
                to.words(" anew each time, since ")
                    .clause(&**open)
                    .words(" is not determined")
                    .advice()
                    .not_yet(decided_by)
                    .words(", or, if other text is to decide it, ")
                    .words(apart);
            }
            Finding::UnfoldInReadMoreThanOnce => {
                to.words("antt reads this `unfold … in` more than once, as it reads text beneath a face that splits, such as `i = 0 ∨ j = 0`, and cannot yet make the readings agree here. It cannot at a subtype or a partial type, for one")
                    .advice()
                    .words("put the `unfold … in` further out, or move it into a definition of its own and use that name here");
            }
            Finding::UnfoldInTakesAnIdleVariable { variable } => {
                to.words("what antt inferred in this `unfold … in` names `")
                    .name(variable)
                    .words("`, which neither its text nor its type needs, so the constant that stands for the form would take it as an argument")
                    .advice()
                    .words("write out what is left to inference there (a `_`, an implicit argument, a type), or bind the part that names `")
                    .name(variable)
                    .words("` by a typed `let` outside the form");
            }
            Finding::UnfoldInUsesARecursiveCall => {
                to.words("this `unfold … in` uses the result of a recursive call over which it cannot be lifted yet: the argument that gets smaller names a variable that is bound inside the form, or fits the call only there, or a blank of the call is read by what is forced, or the type of a variable around the form names it (nor is a recursive call in a `where` function supported)")
                    .advice()
                    .words("hand the result in: pass it to a `where` function that holds the `unfold … in`");
            }
        }
    }
}

impl Finding {
    /// The match that this finding refuses, if the finding is one of the compiler of matches' refusals ([`super::Matter::of_a_match`]).
    pub(super) fn of_a_match(&self) -> Option<&Of> {
        match self {
            Finding::MatchCallBesideADimensionOrAnArgumentAtAPretype { of, .. }
            | Finding::MatchMutualFunctionHasADimensionOrAnArgumentAtAPretype { of, .. }
            | Finding::MatchMutualFunctionHasNoArgumentToRecurseOn { of, .. }
            | Finding::MatchMutualFunctionsDifferInLevelArguments { of, .. }
            | Finding::MatchMutualFunctionsDifferInParameters { of, .. }
            | Finding::MatchMutualFunctionsDifferInTheKindOfAParameter { of, .. }
            | Finding::MatchMutualFunctionsRecurseOnUnrelatedTypes { of, .. }
            | Finding::MatchProofAmongTheArguments { of }
            | Finding::MatchSplitInsideACube { of, .. } => Some(of),
            _ => None,
        }
    }
}
