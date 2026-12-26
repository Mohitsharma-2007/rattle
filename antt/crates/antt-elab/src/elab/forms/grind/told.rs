// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What `grind` finds, as data and in words.

use super::*;
use antt_elab::matter::any_tactic::Recurs;

antt_elab::shaped! {
/// What `grind`'s own code finds. `tactic`: `grind`, or `grind_qf`, which runs the same code on facts alone.
pub enum Finding of a tactic {
    /// It stopped at a limit of its own.
    CountMet = "grind-count-met" in TacticRefused, BoundMet {
        tactic: NamedItem,
        count: Count,
        /// the call's `steps n` or `fits n` has lowered the limit
        lowered: bool,
        /// with `Splits`: what was met is how deep a split stands in cases and binders, not how many were made
        too_deep: bool,
        /// values at which the goal fails by the facts that it had used
        so_far: Option<Box<FailsAt>>,
        not_taken: Box<NotTaken>,
        /// with `Nesting`: a function in which it nests, if one is known
        recurs: Option<Box<Recurs>>,
    },
    /// The kernel has checked that the hypotheses hold, and the goal fails, at closed values for all the variables: these, among others.
    GoalFails = "grind-goal-fails" in NoProofFound, NothingFound {
        at: Box<FailsAt>,
        /// variables that the text can't write, such as the result of a recursive call: only their types are known
        unnamed: Vec<ShownTerm>,
    },
    /// The goal is not determined yet. The elaborator's own refusal says which unknown is open.
    GoalIsNotDetermined = "grind-goal-is-not-determined" in CannotInfer, NotDeterminedYet { tactic: NamedItem, refusal: HeldMessage },
    /// The call does not have the theorems of the `nat` extension, from which the tactic builds its proofs.
    NoKit = "grind-has-no-kit" in TacticRefused, CallIllFormed {
        tactic: NamedItem,
        /// the `use` line that brings them
        add: Box<antt_elab::message::Import>,
    },
    /// The mark `←` stands on an entry.
    MarkOnAnEntry = "grind-mark-on-an-entry" in TacticRefused, EntryUnusable { tactic: NamedItem, entry: Quoted },
    /// The list of `grind_qf` names a lemma, which it takes at no term.
    LemmaInTheList = "grind-qf-lemma-in-the-list" in TacticRefused, EntryUnusable { entry: Quoted },
    /// The goal does not follow from the facts alone: it fails at these values, if nothing more is known of the terms that are named.
    NotFromTheFacts = "grind-qf-not-from-the-facts" in NoProofFound, NothingFound {
        /// terms that it read as unknowns
        terms: Vec<ShownTerm>,
        /// pairs of terms of a recursive type, of which only induction tells whether they are equal
        equations: Vec<TermAt>,
        at: Box<FailsAt>,
    },
    /// No proof was found, and something in sight is outside the fragment that `grind_qf` decides: the goal may hold.
    BeyondTheFragment = "grind-qf-beyond-the-fragment" in TacticRefused, NothingFound {
        /// statements that bind a variable or equate what is not plain data, and terms that hold code, have a dependent type or were too slow to read
        parts: Vec<ShownTerm>,
        /// how many more it met
        more: usize,
        /// values at which the goal fails by the other facts
        at: Box<FailsAt>,
    },
    /// It found no proof. Any values that it shows may not respect what it did not look into: no counterexample.
    NotLookedInto = "grind-not-looked-into" in NoProofFound, NothingFound {
        /// terms whose meaning no listed lemma gives
        terms: Vec<ShownTerm>,
        /// pairs of terms of which it did not settle whether they are equal
        equations: Vec<TermAt>,
        /// a hypothesis speaks of all values of a variable, and was taken at some
        a_general_fact: bool,
        /// lemmas that the list names, of which it had taken no instance when it stopped
        fit_nothing: Vec<Quoted>,
        /// others that it names, of which it had applied no instance
        never_applied: Vec<Quoted>,
        not_taken: Box<NotTaken>,
        at: Box<FailsAt>,
    },
    /// The kernel refuses the proof that was written: a step rewrites what a type beside it depends on, or takes a term at another type.
    ProofIsIllTyped = "grind-proof-is-ill-typed" in RewriteMotiveIllTyped, KernelRefusedWhatWasBuilt { tactic: NamedItem, refusal: Box<KernelsRefusal> },
    /// It met a form of which it can build no proof.
    OutsideTheFragment = "grind-outside-the-fragment" in TacticRefused, NothingFound {
        tactic: NamedItem,
        met: Outside,
        /// the call is `grind_qf`'s, or was made as one to its end
        facts_alone: bool,
    },
}
}

antt_elab::shaped! {
/// Values at which the goal fails.
pub struct FailsAt {
    /// which found them
    pub tactic: NamedItem,
    /// the part of the goal that was to be proved; none where it is too long to show
    pub part: Option<ShownTerm>,
    pub values: Vec<TermAt>,
    /// how many more terms have a value
    pub more: usize,
    /// that part, if the call cannot build it from its fields, and the values are not checked
    pub shut: Option<Shut>,
}
}

antt_elab::shaped! {
/// What had no instance in the first search.
pub struct NotTaken {
    /// the first few hypotheses, or fields of such, that it read as lemmas
    pub hypotheses: Vec<Quoted>,
}
}

antt_elab::shaped! {
/// A term and the value that it is taken to have; or the two sides of an equation.
pub struct TermAt {
    pub term: ShownTerm,
    pub value: ShownTerm,
}
}

antt_elab::shaped! {
/// A count of `grind`'s.
pub enum Count {
    /// the steps that the call may take
    Steps { most: u64 },
    /// case splits
    Splits,
    /// the cases of `-`, `min`, `max`, `%` and `≢` inside the arithmetic
    Cases,
    /// terms in sight
    Terms,
    /// instances of lemmas
    Instances,
    /// the ways in which one lemma's key fits the terms in sight
    Ways,
    /// how far from the text, or from the goal, a lemma is taken
    Reach,
    /// the times that a lemma's key is held against a term
    Matches,
    /// comparisons of terms that differ only in code that is not looked into, and attempts to prove premises as goals of their own
    Comparisons,
    /// the work of the solver for numbers
    Arithmetic,
    /// how deep a statement is taken apart
    Depth,
    /// the types that are read to see whether they are statements
    Types,
    /// the parts of one statement
    Parts,
    /// the pairs of parts that are gone through in two values that are to be equal
    Pairs,
    /// the terms split on in one case, past which no term of a recursive type is split on
    Unrolled,
    /// the arguments of a function that is read as a lemma
    Arguments,
    /// records and pairs opened
    Records,
    /// the size of a term that is written into the proof
    Size,
    /// the steps for computing the goal and the hypotheses at trial values
    Check,
    /// how deep a computation nests
    Nesting,
}
}

antt_elab::shaped! {
/// A form that is outside what `grind` builds proofs of.
pub enum Outside {
    /// a function of a dimension, of a cofibration or of a face's proof
    GoalOverTheInterval,
    /// a field of the goal that is a value, where no value that was tried proves the later fields
    ValueToBeFound,
    /// a data type with indices or path constructors
    DataType,
    /// an equation under a function or record type that binds a variable
    UnderABinder,
    /// a term whose type or parts it cannot work out
    TypeNotTold,
    /// a chain of equations that changes type more than once
    TypeChangesTwice,
}
}

impl Worded for FailsAt {
    fn word(&self, to: &mut Wording) {
        to.words("the goal fails");
        if let Some(part) = &self.part {
            let goes_on = if self.values.is_empty() { "`" } else { "`," };
            to.words(", where it asks for `").term(part).words(goes_on);
        }
        // The words name twelve values, or thirteen where that is all of them; `values` has every one.
        let named = match self.values.len() {
            ..=13 => self.values.len(),
            _ => 12,
        };
        for (i, TermAt { term, value }) in self.values.iter().take(named).enumerate() {
            to.words(if i == 0 { " at `" } else { ", `" })
                .term(term)
                .words("` = `")
                .term(value)
                .words("`");
        }
        let more = self.more + self.values.len() - named;
        if more > 0 {
            to.words(", and ").number(more as u64).words(" more terms");
        }
        if let Some(shut) = &self.shut {
            to.clause(shut);
        }
    }
}

impl Count {
    pub(crate) fn word<'w>(
        &self,
        to: &'w mut Wording,
        (tactic, too_deep): (&NamedItem, bool),
        recurs: Option<&Recurs>,
    ) -> &'w mut Wording {
        match self {
            Count::Steps { most } => to
                .number(*most)
                .words(" steps (`steps n` at the end of a call of `")
                .name(tactic)
                .words("` sets it, up to 12800000)"),
            Count::Splits if !too_deep => to.words("case splits"),
            Count::Splits => {
                to.words("depth for a case split (each case and each binder around it counts)")
            }
            Count::Cases => {
                to.words("cases inside the arithmetic (`-`, `min`, `max`, `%` and `≢` make them)")
            }
            Count::Terms => to.words("terms"),
            Count::Instances => to.words("instances of lemmas"),
            Count::Ways => to.words("ways to fit one lemma to the terms in sight"),
            Count::Reach => to.words("distance from the text at which lemmas are taken"),
            Count::Matches => to.words("matches of lemmas against terms"),
            Count::Comparisons => to.words("comparisons of terms and attempts to prove premises"),
            Count::Arithmetic => to.words("work on numbers"),
            Count::Depth => to.words("depth in a statement"),
            Count::Types => to.words("types looked through for statements"),
            Count::Parts => to.words("parts in one statement"),
            Count::Pairs => to.words("parts compared in values that are to be equal"),
            Count::Unrolled => to.words("splits in one case, past which no list or tree is split"),
            Count::Arguments => to.words("arguments of a lemma"),
            Count::Records => to.words("records and pairs opened"),
            Count::Size => to.words("term size"),
            Count::Check => {
                to.words("steps for computing the goal and the hypotheses at trial values")
            }
            Count::Nesting => {
                to.words("depth in what it computes");
                if let Some(it) = recurs {
                    to.words(", in `").name(&it.function).words("`");
                }
                to.words(" (no option changes that)")
            }
        }
    }
}

impl Worded for Finding {
    fn word(&self, to: &mut Wording) {
        match self {
            Finding::CountMet {
                tactic,
                count,
                lowered,
                too_deep,
                so_far,
                not_taken: _,
                recurs,
            } => {
                ticked(to, tactic).words(" stopped at its own limit of ");
                count.word(to, (tactic, *too_deep), recurs.as_deref());
                if *lowered {
                    to.words(" (lowered by this call's `steps n` or `fits n`)");
                }
                to.words(", so the goal may hold");
                if let Some(at) = so_far {
                    to.words(". By the facts that it had used, ").clause(&**at);
                }
                to.advice().words(
                    "prove a part of the goal as a lemma of its own, with fewer hypotheses in reach",
                );
                if let Some(it) = recurs {
                    to.clause(&**it);
                }
            }
            Finding::GoalFails { at, unnamed } => {
                ticked(to, &at.tactic).words(": the goal does not follow");
                for (i, term) in unnamed.iter().enumerate() {
                    to.words(match i {
                        0 => " as it is posed here, where nothing but the type is known of `",
                        _ => ", `",
                    });
                    to.term(term).words("`");
                }
                to.words(". The hypotheses hold, and ").clause(&**at);
                to.advice().words(match at.values.is_empty() {
                    true => "change the statement, or bring in a hypothesis that makes it hold",
                    false => "change the statement, or bring in a hypothesis that rules out the values shown",
                });
            }
            Finding::GoalIsNotDetermined { tactic, refusal } => {
                ticked(to, tactic).words(": ").held(refusal);
            }
            Finding::NoKit { tactic, add } => {
                omega::has_no_kit(ticked(to, tactic), add);
            }
            Finding::LemmaInTheList { entry } => {
                to.words("`grind_qf` takes facts alone, and `")
                    .quoted(entry)
                    .words("` is a lemma with variables");
                to.advice()
                    .words("list it at its arguments, or call `grind`, which looks for them");
            }
            Finding::NotFromTheFacts {
                terms,
                equations,
                at,
            } => {
                to.words("`grind_qf` finds no proof");
                if let (true, Some(part)) = (at.values.is_empty(), &at.part) {
                    to.words(" of `").term(part).words("`");
                }
                to.words(" from the facts alone");
                if !at.values.is_empty() {
                    to.words(". As far as they tell, ").clause(&**at);
                }
                for (i, term) in terms.iter().enumerate() {
                    to.words(if i == 0 {
                        ". It knows nothing more about `"
                    } else {
                        ", `"
                    })
                    .term(term)
                    .words("`");
                }
                for TermAt { term, value } in equations {
                    to.words(". It does not settle whether `")
                        .term(term)
                        .words("` is `")
                        .term(value)
                        .words("`");
                }
                to.advice().words("list the fact that is missing, such as a lemma at its arguments; or call `grind`, which looks for one");
            }
            Finding::BeyondTheFragment { parts, more, at } => {
                to.words("`grind_qf` finds no proof, but the goal may hold: it decides only first-order, simply typed facts and goals, and leaves a slow value far down in a list unread");
                for (i, part) in parts.iter().enumerate() {
                    to.words(if i == 0 { ". Outside that: `" } else { ", `" })
                        .term(part)
                        .words("`");
                }
                if *more > 0 {
                    to.words(if parts.is_empty() {
                        ". Parts outside that: "
                    } else {
                        ", and more: "
                    })
                    .number(*more as u64);
                }
                if !at.values.is_empty() {
                    to.words(". By the other facts alone, ").clause(&**at);
                }
                to.advice().words(
                    "list a hypothesis at its arguments, write the step by hand, or call `grind`",
                );
            }
            Finding::MarkOnAnEntry { tactic, entry } => {
                ticked(to, tactic).words(" takes an equation either way round, so its list has no use for the mark in `")
                    .quoted(entry)
                    .words("`");
                to.advice().words("take the mark off");
            }
            Finding::NotLookedInto {
                terms,
                equations,
                a_general_fact,
                fit_nothing,
                never_applied,
                not_taken: _,
                at,
            } => {
                let nothing = terms.is_empty() && equations.is_empty() && !a_general_fact;
                let values = !at.values.is_empty();
                to.words("`grind` found no proof");
                if let (false, Some(part)) = (values, &at.part) {
                    to.words(" of `").term(part).words("`");
                }
                to.words(match (nothing, values) {
                    (true, true) => ", and could not check its values",
                    (true, false) => "",
                    (false, _) => ". It did not look into ",
                });
                for (i, term) in terms.iter().enumerate() {
                    to.words(if i == 0 { "`" } else { ", `" })
                        .term(term)
                        .words("`");
                }
                for (i, TermAt { term, value }) in equations.iter().enumerate() {
                    to.words(if i == 0 && terms.is_empty() {
                        "whether `"
                    } else {
                        ", whether `"
                    })
                    .term(term)
                    .words("` is `")
                    .term(value)
                    .words("`");
                }
                if *a_general_fact {
                    to.words(if terms.is_empty() && equations.is_empty() {
                        ""
                    } else {
                        ", nor "
                    })
                    .words(
                        "every instance of a hypothesis that holds for all values of a variable",
                    );
                }
                if values {
                    to.words(", so these may not break the goal: ")
                        .clause(&**at);
                }
                let unused = [
                    (
                        fit_nothing,
                        ". Up to there it found no term at which to take `",
                    ),
                    (never_applied, ". Up to there it did not apply `"),
                ];
                for (lemmas, first) in unused {
                    for (i, lemma) in lemmas.iter().enumerate() {
                        to.words(if i == 0 { first } else { ", `" })
                            .quoted(lemma)
                            .words("`");
                    }
                }
                if !never_applied.is_empty() {
                    to.words(": a premise was not proved, or the conclusion said nothing new");
                }
                if let Some(lemma) = fit_nothing.first().or(never_applied.first()) {
                    to.advice()
                        .words("`")
                        .quoted(lemma)
                        .words("` was not used so far: list it with the arguments that you mean, or list another lemma; to apply it backward from the goal, try `search` with it");
                    return;
                }
                to.advice().words(match (nothing, terms.is_empty() && equations.is_empty()) {
                    (true, _) if !values => "list a lemma or a constructor that proves it, or write the proof by hand",
                    (true, _) => "check the values shown by hand: change the goal if they break it, or list a lemma that rules them out",
                    (false, true) => "list the instance that you need, `grind (h a)`",
                    (false, false) if *a_general_fact => "list a lemma about the terms that it did not look into, or the instance that you need, `grind (h a)`",
                    (false, false) => "list a lemma about the terms that it did not look into",
                });
            }
            Finding::ProofIsIllTyped { tactic, refusal } => {
                ticked(to, tactic).words(": the proof that it wrote is not well typed: ");
                refusal.sentence(to);
                to.words(". That says nothing against the goal: a step rewrites what a type beside it depends on, or takes a term at another type");
                refusal.whose_and_then(to);
                to.advice()
                    .words("take a step yourself and call it on the rest: `rw e ")
                    .name(tactic)
                    .words("` with an equation in reach, or a clause for each case of a variable; or bind an equation that is not needed as `_`");
            }
            Finding::OutsideTheFragment {
                tactic,
                met,
                facts_alone,
            } => {
                ticked(to, tactic)
                    .words(" builds no proof here: it met ")
                    .words(match met {
                        Outside::GoalOverTheInterval => "a function of a dimension or of a face",
                        Outside::ValueToBeFound => {
                            "a field that is a value, and found no value for it at which it proves the later fields"
                        }
                        Outside::DataType => "a data type with indices or path constructors",
                        Outside::UnderABinder => {
                            "an equation under a function or record type that binds a variable"
                        }
                        Outside::TypeNotTold => "a term whose type or parts it cannot work out",
                        Outside::TypeChangesTwice => {
                            "a chain of equations that changes type more than once"
                        }
                    });
                let Outside::ValueToBeFound = met else {
                    (to.advice().words("write that step by hand, and call `"))
                        .name(tactic)
                        .words("` for what is left");
                    return;
                };
                to.advice();
                if !facts_alone {
                    to.words("if a hypothesis is needed at a variable that the goal binds, try `grind_qf` with only facts in its list; otherwise ");
                }
                (to.words("write each value, and call `").name(tactic))
                    .words("` for each other field: `(v, ")
                    .name(tactic)
                    .words(" L, ")
                    .name(tactic)
                    .words(" L)` for a value and two fields after it");
            }
        }
    }
}

pub(crate) fn ticked<'w>(to: &'w mut Wording, tactic: &NamedItem) -> &'w mut Wording {
    to.words("`").name(tactic).words("`")
}

/// Whether `refusal` is `grind`'s, and has [`FailsAt::shut`].
pub(crate) fn tells_of_a_private_field(refusal: &HeldMessage) -> bool {
    let by = refusal.message().matter().and_then(|it| it.by_a_tactic());
    matches!(
        by.and_then(|it| it.as_a::<Finding>()),
        Some(Finding::NotLookedInto { at, .. } | Finding::CountMet { so_far: Some(at), .. }) if at.shut.is_some()
    )
}
