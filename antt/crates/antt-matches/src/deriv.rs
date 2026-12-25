// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The derivation as data: the seam between the code that decides and the code that emits.
//!
//! "A step of a derivation is a struct whose only constructor takes the tokens of its premises, and
//! takes its data out of them … The emitting code takes derivation steps and nothing else" (19.3).
//! So the deciding code ([`crate::unify`], [`crate::tree`], [`crate::split`], [`crate::rec`],
//! [`crate::elim`]) makes these records, and [`crate::lower`] reads them and picks nothing.
//!
//! **The form of every record.** A record `X` is a sealed wrapper round a plain struct `XParts` whose
//! fields are public. Anyone can make an `XParts`; only `X`'s constructor, here, makes an `X`, and it
//! wants the tokens. The emitting code takes `&X` and reads `x.parts()`: a shared loan, so what was
//! asked about cannot be changed afterward either.
//!
//! **How it is used.** A variable ends with the [`crate::sem::Sem::scope`] in which it was made, so
//! nothing is emitted after the fact from a finished tree. The driver recurses. Inside one scope for
//! a case, [`crate::unify::equations`] takes the equations one by one and gives back the new state
//! with the steps; the subtree beneath is built to a term; then [`crate::lower::steps()`] wraps the
//! steps round that term, the last step innermost. So a step is enough, with the term *rest* of the
//! state that it leaves, to build its own term while its variables are alive. A refuted case has the
//! steps taken so far and the refuting one last, and no *rest*.
//!
//! Each record holds what its rule's term needs (7.1 to 7.9, 8.1, 5.1, 11.6, 11.7, 9.7). What a
//! motive binds for itself (w' and q' of 7.9, α of 7.2 and 7.7, the ȳ and x' of 5.1) is made by the
//! emitting code in a scope of its own, and stands in no record.

use std::rc::Rc;

use crate::judge::{AllStay, HangsPast, LivesBefore, OneElement, Shut, Witnessed};
use crate::sem::{Bound, ElimHead, Side, Subject, Tele, Typed, Types};
use crate::state::{Cube, Entry, EquationAt, Member, NodeId, Served, State};
use crate::text::ClauseId;

/// Declares a record: the sealed wrapper round its parts, with the one reader.
macro_rules! sealed {
    ($(#[$doc:meta])* $name:ident($parts:ident)) => {
        $(#[$doc])*
        pub struct $name<T: Types>($parts<T>);

        impl<T: Types> $name<T> {
            /// What the emitting code reads.
            pub fn parts(&self) -> &$parts<T> {
                &self.0
            }
        }
    };
}

/// What every rule that binds again has in hand (7.0, 9.3, 9.5): Ξ as it stood, and the goal.
pub struct Frame<T: Types> {
    /// Ξ as it stood before the rule, in order: every movable entry after the variable in hand,
    /// less what the step leaves out (6.3). The rule's term has the type `Π Ξ. G` and is applied to
    /// Ξ.
    pub xi: Vec<Entry<T>>,
    /// G, before the rule.
    pub goal: T::V,
    /// κ₀, where `G : Type κ₀`: that there is one is the premise "G is a Kan type" (15.4).
    pub goal_level: T::Lv,
}

/// A term that the deciding code needed as a value: the state goes through `[ap(…)/q]` (7.2, 7.7),
/// so the `ap` is emitted before its step is made, and the step's term uses the same one.
pub struct Emitted<T: Types> {
    /// The term.
    pub tm: T::Tm,
    /// Its value.
    pub value: T::V,
}

/// The head form of a data type, with the type's own level (2.2, 9.5).
pub struct DataHead<T: Types> {
    /// Y.
    pub sort: T::Sort,
    /// ℓ̄.
    pub levels: Vec<T::Lv>,
    /// ps_Y, each with its type.
    pub ps: Vec<Typed<T::V>>,
    /// ℓ_Y, where the type stands in `Type ℓ_Y` (9.5).
    pub level: T::Lv,
}

// ---------------------------------------------------------------------------------------------
// Section 7: the steps
// ---------------------------------------------------------------------------------------------

/// A step of a case's equations (7.0), or an opening among them (8.2).
pub enum Step<T: Types> {
    /// 7.1.
    OneElement(OneElementStep<T>),
    /// 7.2.
    Record(RecordStep<T>),
    /// 7.4, conflict. It refutes: it is the last step, and has no *rest*.
    Conflict(Conflict<T>),
    /// 7.4, cycle. It refutes likewise.
    Cycle(Cycle<T>),
    /// 7.5 and 7.6, by 7.9.
    Solution(Solution<T>),
    /// 7.7.
    Heads(Heads<T>),
    /// 8.2.
    Opening(Opening<T>),
}

impl<T: Types> Step<T> {
    /// Whether the step refutes the case (5.3).
    pub fn refutes(&self) -> bool {
        matches!(self, Step::Conflict(_) | Step::Cycle(_))
    }

    /// Ξ as it stood, and G, before the step.
    pub fn frame(&self) -> &Frame<T> {
        match self {
            Step::OneElement(x) => &x.parts().frame,
            Step::Record(x) => &x.parts().frame,
            Step::Conflict(x) => &x.parts().frame,
            Step::Cycle(x) => &x.parts().frame,
            Step::Solution(x) => &x.parts().frame,
            Step::Heads(x) => &x.parts().frame,
            Step::Opening(x) => &x.parts().frame,
        }
    }

    /// Ξ under its new binders; nothing at a step that refutes.
    pub fn rebound(&self) -> &[Entry<T>] {
        match self {
            Step::OneElement(x) => &x.parts().rebound,
            Step::Record(x) => &x.parts().rebound,
            Step::Conflict(_) | Step::Cycle(_) => &[],
            Step::Solution(x) => &x.parts().rebound,
            Step::Heads(x) => &x.parts().rebound,
            Step::Opening(x) => &x.parts().rebound,
        }
    }
}

/// Which step it is ([`Outcome::taken`]): the number of its section, and at a solution by what and on which side.
pub type Taken = (u8, Option<(SolvedBy, Side)>);

impl<T: Types> Outcome<T> {
    /// Which steps were taken.
    pub fn taken(&self) -> Vec<Taken> {
        let (Outcome::Yes { steps, .. } | Outcome::Refuted { steps }) = self;
        (steps.iter())
            .map(|step| match step {
                Step::OneElement(_) => (71, None),
                Step::Record(_) => (72, None),
                Step::Conflict(_) => (73, None),
                Step::Cycle(_) => (74, None),
                Step::Solution(it) => (79, Some((it.parts().by, it.parts().side))),
                Step::Heads(_) => (77, None),
                Step::Opening(_) => (82, None),
            })
            .collect()
    }
}

/// The outcome of a case's equations (5.3). *Stuck* is a refusal, and no outcome.
pub enum Outcome<T: Types> {
    /// No equation is left.
    Yes {
        /// The state that section 7 leaves: the subtree's.
        state: Box<State<T>>,
        /// The steps, in the order in which they were taken.
        steps: Vec<Step<T>>,
    },
    /// The case is closed by 7.4's term. (Whoever wants the label at the case, for 4.9's
    /// `Unreachable`, clones it before it hands the state to [`crate::unify::equations`].)
    Refuted {
        /// The steps taken, the refuting one last.
        steps: Vec<Step<T>>,
    },
}

sealed! {
    /// One element (7.1): `J T v (λ _ q'. Π Ξ[q'/q]. G[q'/q]) (λ Ξ. rest) u q Ξ`.
    OneElementStep(OneElementParts)
}

/// What 7.1's term needs.
pub struct OneElementParts<T: Types> {
    /// The equation in hand. Its T is the type that has one element.
    pub q: EquationAt<T>,
    /// Ξ and G.
    pub frame: Frame<T>,
    /// Ξ under its new binders: what `λ Ξ. rest` binds.
    pub rebound: Vec<Entry<T>>,
}

impl<T: Types> OneElementStep<T> {
    /// Premises: T has one element (the guard); the type of what stays lives before q (15.2).
    pub fn new(
        mut q: EquationAt<T>,
        one: OneElement<T>,
        stays: AllStay<T>,
        frame: Frame<T>,
        rebound: Vec<Entry<T>>,
    ) -> Self {
        let _ = stays;
        q.equation.ty = one.ty();
        OneElementStep(OneElementParts { q, frame, rebound })
    }
}

sealed! {
    /// Record (7.2): one field and the rest.
    RecordStep(RecordParts)
}

/// What 7.2's term needs.
pub struct RecordParts<T: Types> {
    /// The equation in hand, at a record type.
    pub q: EquationAt<T>,
    /// The fields of T's OWN head form: at a q₂ of an earlier Record step, L's own.
    pub fields: Vec<T::Field>,
    /// Their types.
    pub tele: Tele<T>,
    /// The fields of the head form of this step's own L, the later fields as one type: `⟨b , r⟩` wants
    /// r's projections, and the emitting code asks no head form. Empty with two fields or fewer.
    pub later: Vec<T::Field>,
    /// q₁, and q₂ unless one field was left: they stand where q stood.
    pub parts: Vec<EquationAt<T>>,
    /// `ap(u, q₁, q₂)`, which the state has for q.
    pub ap: Emitted<T>,
    /// Ξ and G.
    pub frame: Frame<T>,
    /// Ξ under its new binders.
    pub rebound: Vec<Entry<T>>,
}

/// Why an equation at a record type is taken apart, and not solved whole (7.0): the second half of Record's guard. The first
/// two are matters of the derivation so far and of a declaration, and have no token.
pub enum Apart<T: Types> {
    /// It is the q₂ of a Record step at three fields or more, the rest of the later fields: its parent chose (7.0).
    TheRestOfARecord,
    /// 7.2a: its place is bare, and the field that the place holds has been opened. Neither side is read.
    AtAnOpenedPlace,
    /// 7.5 and 7.6 at a record type: a premise "x lives before w" said no, and that no holds at every instance.
    PassedOn {
        /// x hangs past w.
        hangs: HangsPast<T>,
        /// The other side is shut: w stays the variable in question.
        shut: Shut<T>,
    },
    /// 7.2b: no step above has fired, and each side is shut.
    BySides {
        /// The target's side; none where it IS a field of this case, which 7.6 never makes a candidate.
        target: Option<Shut<T>>,
        /// The scrutinee's side.
        scrutinee: Shut<T>,
    },
}

impl<T: Types> RecordStep<T> {
    /// Premise: the type of what stays lives before q (15.2). The guard is T's head form, whose
    /// parts are `fields` and `tele`, and `by`.
    pub fn new(by: Apart<T>, stays: AllStay<T>, parts: RecordParts<T>) -> Self {
        let _ = (by, stays);
        RecordStep(parts)
    }
}

sealed! {
    /// Refute by conflict (7.4): `Y.no_confusion ps_Y (Π Ξ. G) v u q Ξ`.
    Conflict(ConflictParts)
}

/// What the conflict's term needs.
pub struct ConflictParts<T: Types> {
    /// The equation in hand.
    pub q: EquationAt<T>,
    /// T's head form.
    pub data: DataHead<T>,
    /// The head constructor of the target's side, then of the scrutinee's: two different ones.
    pub heads: (T::Con, T::Con),
    /// ī, where T is an indexed family or `no_confusion` is not derived for it (7.3).
    pub indices: Option<Vec<T::V>>,
    /// Ξ and G.
    pub frame: Frame<T>,
}

impl<T: Types> Conflict<T> {
    /// Premise: the type of what stays lives before q (15.2). The guard is three head forms.
    pub fn new(stays: AllStay<T>, parts: ConflictParts<T>) -> Self {
        let _ = stays;
        Conflict(parts)
    }
}

sealed! {
    /// Refute by cycle (7.4): `Y.rec_below {ℓ̄ κ'} ps_Y P F x q Ξ`.
    Cycle(CycleParts)
}

/// What the cycle's term needs.
pub struct CycleParts<T: Types> {
    /// The equation in hand.
    pub q: EquationAt<T>,
    /// T's head form.
    pub data: DataHead<T>,
    /// The side that IS the live variable x.
    pub side: Side,
    /// x.
    pub x: T::Var,
    /// The way from the other side t down to x, outermost layer first: what the search saw.
    pub path: Vec<CycleLayer<T>>,
    /// Ξ and G.
    pub frame: Frame<T>,
}

/// A layer of 7.4's `C[z]`, which is t with z at the position that the search found, and there alone:
/// so every layer brings all its fields.
pub struct CycleLayer<T: Types> {
    /// The layer's head constructor.
    pub con: T::Con,
    /// All its fields, as the head form gave them.
    pub fields: Vec<Typed<T::V>>,
    /// The declared position of the field through which the way goes on.
    pub position: usize,
    /// r: that field's number among the recursive fields, for `.(2r+1)` and `.(2r)` (9.6).
    pub nth: usize,
}

impl<T: Types> Cycle<T> {
    /// Premises: the type of what stays lives before q (15.2); each field that the search passed
    /// over lives before x.
    pub fn new(stays: AllStay<T>, passed_over: Vec<LivesBefore<T>>, parts: CycleParts<T>) -> Self {
        let _ = (stays, passed_over);
        Cycle(parts)
    }
}

sealed! {
    /// A solution `w ≔ a` (7.9), of Field (7.5) or of Binder (7.6): J where w is on the scrutinee's
    /// side, J' where it is on the target's.
    Solution(SolutionParts)
}

/// Which step solved (7.5, 7.6).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SolvedBy {
    /// Field: w is a field of the case, on the target's side.
    Field,
    /// Binder.
    Binder,
}

/// What 7.9's term needs.
pub struct SolutionParts<T: Types> {
    /// Which step.
    pub by: SolvedBy,
    /// The equation in hand. q is left out of Ξ: the J binds it by itself.
    pub q: EquationAt<T>,
    /// The side on which w stands.
    pub side: Side,
    /// w.
    pub w: T::Var,
    /// T.
    pub ty: T::V,
    /// a, as the other side has it.
    pub a: T::V,
    /// a', the witness (17.1): what the J is stated at, and what the state has for w.
    pub witness: T::V,
    /// Ξ and G.
    pub frame: Frame<T>,
    /// Ξ under its new binders.
    pub rebound: Vec<Entry<T>>,
}

impl<T: Types> Solution<T> {
    /// Premises, as 7.5 and 7.6 order them (the wall is a matter of positions, and has no token):
    /// what stays (15.2); what is left out (6.3), each type with its witness, which the step has put
    /// in the state (17.3, 2); T lives before w; the other side lives before w, or does but for Σ°,
    /// with its witness. **w IS `other`'s `before`, a its subject, T `ty`'s.**
    pub fn new(
        by: SolvedBy,
        q: EquationAt<T>,
        side: Side,
        stays: AllStay<T>,
        left_out: Vec<Witnessed<T>>,
        ty: LivesBefore<T>,
        other: Witnessed<T>,
        frame: Frame<T>,
        rebound: Vec<Entry<T>>,
    ) -> Self {
        let _ = (stays, left_out);
        debug_assert!(ty.before() == other.of().before(), "two yeses about one w");
        let a = match other.of().subject() {
            Subject::Value(t) => t.value,
            Subject::Type(ty) => ty,
        };
        Solution(SolutionParts {
            by,
            q,
            side,
            w: other.of().before(),
            ty: ty.subject().ty(),
            a,
            witness: other.witness(),
            frame,
            rebound,
        })
    }
}

sealed! {
    /// Heads (7.7): `Y.no_confusion ps_Y (Π Ξ. G) v u q (λ q̄'' α. J' … (λ Ξ. rest) q α) Ξ`.
    Heads(HeadsParts)
}

/// What 7.7's term needs.
pub struct HeadsParts<T: Types> {
    /// The equation in hand.
    pub q: EquationAt<T>,
    /// T's head form.
    pub data: DataHead<T>,
    /// c, the head constructor of both sides.
    pub con: T::Con,
    /// b̄, the fields of the target's side.
    pub target_fields: Vec<Typed<T::V>>,
    /// ā, the fields of the scrutinee's side.
    pub scrutinee_fields: Vec<Typed<T::V>>,
    /// q̄'', one for each field: they stand where q stood.
    pub parts: Vec<EquationAt<T>>,
    /// `Y.ap_c ps_Y b̄ ā q̄''`, which the state has for q.
    pub ap: Emitted<T>,
    /// Ξ and G.
    pub frame: Frame<T>,
    /// Ξ under its new binders.
    pub rebound: Vec<Entry<T>>,
    /// 7.12: the layers of c that the step takes at once. Then b̄ and ā are what lies beneath them all.
    pub layers: Option<crate::sem::Layers<T>>,
    /// 7.3: c is a constructor of an indexed family. Then q̄'' is one equation, between the free fields, or none.
    pub invertible: Option<Invertible<T>>,
}

/// A constructor of an indexed family whose declared indices are a pattern over its own fields (7.3), at an instance.
pub struct Invertible<T: Types> {
    /// c.
    pub con: T::Con,
    /// How many fields it has.
    pub fields: usize,
    /// The positions of those that the pattern does not hold.
    pub free: Vec<usize>,
    /// The pattern, one place for each index.
    pub pattern: Vec<crate::sem::Place<T>>,
    /// ī, of the equation's type.
    pub indices: Vec<T::V>,
}

impl<T: Types> Heads<T> {
    /// Premise: the type of what stays lives before q (15.2). The guard is three head forms and two
    /// facts of Y's declaration.
    pub fn new(stays: AllStay<T>, parts: HeadsParts<T>) -> Self {
        let _ = stays;
        Heads(parts)
    }
}

sealed! {
    /// An opening (8.1), in the tree or in the equations (8.2): a β-redex at a stated type.
    Opening(OpeningParts)
}

/// What 8.1's term needs.
pub struct OpeningParts<T: Types> {
    /// x, the variable that is opened.
    pub x: Bound<T>,
    /// The record's fields.
    pub fields: Vec<T::Field>,
    /// The components c̄, in field order: they stand where x stood.
    pub components: Vec<Bound<T>>,
    /// Ξ, which is every movable entry after x: nothing is left out of an opening (8.2, 2); and G.
    pub frame: Frame<T>,
    /// Ξ under its new binders.
    pub rebound: Vec<Entry<T>>,
}

impl<T: Types> Opening<T> {
    /// Premise: the type of what stays lives before x (15.2). That T is a record type is a head
    /// form, whose parts are `fields` and the components' types.
    pub fn new(stays: AllStay<T>, parts: OpeningParts<T>) -> Self {
        let _ = stays;
        Opening(parts)
    }
}

// ---------------------------------------------------------------------------------------------
// Sections 5, 9 and 11: the nodes
// ---------------------------------------------------------------------------------------------

/// Whether a split is also a recursion node (11.4, 11.6).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SplitForm {
    /// A plain split (5.1). The kernel's method binds a hypothesis for each recursive field all the
    /// same; it is no entry of the state (9.8).
    Plain,
    /// `ind y` (11.6): each hypothesis is an entry, straight after its field.
    Ind,
}

sealed! {
    /// A split (5.1), an absurd one (4.8) and an `ind` node (11.6) among them:
    /// `elim_X {ℓ̄ κ} ps (λ ȳ x'. Π Σ°. (q̄ : ȳ ≃ ē[ρ]) → Π Δ₂[x̂/x]. G[x̂/x]) m̄ ē x Σ refl̄ Δ₂`.
    Split(SplitParts)
}

/// What 5.1's and 11.6's motive and elimination need.
pub struct SplitParts<T: Types> {
    /// The node's number in the state's records.
    pub node: NodeId,
    /// Plain, or `ind`.
    pub form: SplitForm,
    /// x.
    pub x: Bound<T>,
    /// The head form of x's type. At a node with a reach, `ps` is its witness (17.3, 4).
    pub data: DataHead<T>,
    /// ē, each with its type.
    pub indices: Vec<Typed<T::V>>,
    /// The level of each index's type: "an `Id T a b` has T's level", which joins into κ (9.5).
    pub index_levels: Vec<T::Lv>,
    /// [`crate::sem::Declared::rests_on`]: ŷ_k is y_k carried forward along those positions'
    /// equations (5.1, 9.2). The emitting code asks neither a sort nor a declaration, so
    /// whoever makes the record fills both.
    pub rests_on: Vec<Vec<usize>>,
    /// The reach Σ as it stood, in order (11.5): empty at a plain split.
    pub reach: Vec<Entry<T>>,
    /// Δ₂'s movable entries as they stood, and G.
    pub frame: Frame<T>,
    /// Those of them that the term does not bind again (5.4).
    pub kept: Vec<T::Var>,
    /// Where x stands behind a cube with a face that is no neighbor's (14.4 (a)).
    pub behind: Option<Behind<T>>,
    /// The steps that the equations of each case so far have taken, but for the cases whose cube was put behind them (14.2).
    pub taken: std::cell::RefCell<Vec<(T::Con, Vec<Taken>)>>,
}

impl<T: Types> Split<T> {
    /// Premises: the type of every variable of Δ₂ that stays lives before x, or before e₀ at a node
    /// with a reach (15.2; 11.5, 3); at such a node, each parameter lives before e₀ (11.5, 1). That
    /// T is a data type is a head form; that G is a Kan type is the frame's level.
    pub fn new(stays: AllStay<T>, parameters: Vec<Witnessed<T>>, mut parts: SplitParts<T>) -> Self {
        let _ = stays;
        for (p, witnessed) in parts.data.ps.iter_mut().zip(&parameters) {
            p.value = witnessed.witness();
        }
        Split(parts)
    }

    /// The same split, whose term does not bind `kept` again (5.4).
    pub fn keeping(self, kept: Vec<T::Var>) -> Self {
        Split(SplitParts { kept, ..self.0 })
    }

    /// What the term binds again of Δ₂.
    pub fn bound_again(&self) -> Vec<Entry<T>> {
        let entries = self.0.frame.xi.iter();
        (entries.filter(|e| !self.0.kept.contains(&e.key())).cloned()).collect()
    }
}

/// What the term of a split behind a cube is made of besides (14.4 (a)).
pub struct Behind<T: Types> {
    /// κ, and what stands between it and x: the term binds them anew.
    pub before: Vec<Entry<T>>,
    /// The dimensions of those cubes, in order: x is carried along each.
    pub along: Vec<T::Var>,
    /// The term's own motive: a [`Split`] is wanted for it.
    pub head: std::cell::OnceCell<ElimHead<T>>,
    /// The term's methods so far, each with its constructor's position. (The split's cases go by the ordinary ones.)
    pub methods: std::cell::RefCell<Vec<(usize, T::Tm)>>,
}

/// What 11.3 to 11.5 found for a recursion node, with the yeses of 11.5's premises: made by
/// [`crate::rec::place`], which alone knows why the reach starts where it does, and refuses there; spent
/// by [`crate::split::split`] (an `ind` node) or by `rec::node` (a `rec` node) in [`Split::new`].
pub struct NodeAt<T: Types> {
    /// Σ, by its keys, in Δ's order; it can be empty.
    pub reach: Vec<T::Var>,
    /// The calls that the node serves, which leave S (11.3, 4).
    pub serves: Vec<Served<T>>,
    /// 11.5, 3: the type of each entry of Δ₂ that stays lives before e₀; before y at an empty reach.
    pub stays: AllStay<T>,
    /// 11.5, 1: each parameter lives before e₀, with its witness (17.3, 4).
    pub parameters: Vec<Witnessed<T>>,
    /// The block's members, at a node of a block of functions (11.9): whoever makes the node's record
    /// hands it on into [`crate::state::Recursion::block`].
    pub block: Option<Rc<Vec<Member<T>>>>,
    /// The entries that y's indices name ([`crate::state::Recursion::pinned`]).
    pub pinned: Vec<T::Var>,
}

/// The start of a case (5.2, 11.6, 14.2): what the method's λs bind, **in the order in which they
/// bind it** (9.4), which is the order of the case's state. It has no premise, and so no seal.
pub struct CaseStart<T: Types> {
    /// c.
    pub con: T::Con,
    /// Δc: the fields, in order.
    pub fields: Vec<Bound<T>>,
    /// The hypotheses: for each, the position of its field, straight after which it is bound. There
    /// is one for every recursive field at every split; at a plain split they are bound and are no
    /// entries of the state (9.8).
    pub hypotheses: Vec<(usize, Bound<T>)>,
    /// c's cube, at a path constructor.
    pub cube: Option<Cube<T>>,
    /// Σ°, the reach's copy.
    pub copies: Vec<Entry<T>>,
    /// `q̄ : ū ≃ ē[Σ°]`.
    pub equations: Vec<EquationAt<T>>,
    /// `Δ₂[x̂_c/x]`: the movable entries under their new binders, less those that are kept.
    pub after: Vec<Entry<T>>,
    /// The new binder of each entry that is kept, with the old one, which the method names in its stead (5.4).
    pub kept: Vec<(T::Var, T::Var)>,
}

sealed! {
    /// `rec y` (11.7):
    /// `X.rec_below {ℓ̄ κ} ps P (λ ȳ y' H. λ Σ° q̄ Δ₂. rest) ē y Σ refl̄ Δ₂`.
    Rec(RecParts)
}

/// What 11.7's term needs.
pub struct RecParts<T: Types> {
    /// As a split's: y for x, the reach, Δ₂ and G as they stood; its `form` is not read. **It is made
    /// first,** with 11.5's tokens: H's type is `X.Below ps P ȳ y'`, so P is wanted before H can be
    /// bound, and [`crate::lower::motive`] takes a [`Split`].
    pub at: Split<T>,
    /// ȳ.
    pub index_variables: Vec<Bound<T>>,
    /// y'.
    pub scrutinee: Bound<T>,
    /// H, straight after y'.
    pub below: Bound<T>,
    /// Σ°.
    pub copies: Vec<Entry<T>>,
    /// `q̄ : ȳ ≃ ē[ρ]`.
    pub equations: Vec<EquationAt<T>>,
    /// `Δ₂[ρ, ŷ]` under its new binders.
    pub after: Vec<Entry<T>>,
}

impl<T: Types> Rec<T> {
    /// It has no token of its own: 11.5's premises are those of the [`Split`] that it holds.
    pub fn new(parts: RecParts<T>) -> Self {
        Rec(parts)
    }
}

/// A leaf (9.7): the term is the body's, applied to Δᵍ where 3.8's rider brought one in. It has no
/// premise of this crate's, and so no seal.
pub struct LeafAt<T: Types> {
    /// Whose body.
    pub clause: ClauseId,
    /// Δᵍ, as it stands at the leaf (15.4): the variables with [`crate::state::Role::BroughtIn`], and
    /// the cubes of origin (c) that stand at no place ([`Cube::places`] is `[None]`), in Δ's order.
    pub brought_in: Vec<Entry<T>>,
}
