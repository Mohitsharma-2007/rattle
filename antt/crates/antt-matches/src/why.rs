// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Refusals as data (section 18): [`Why`], [`Failed`], and the small enums that ride on them.
//!
//! A match ends in one of four ways (18.1): admitted, refused, could not tell, internal; and no code
//! turns one into another. A refusal is made in two stages (18.2). The first is here: a [`Failed`],
//! made where the premise fails, whose fields are values with their types, declared things, spans
//! and small enums. It holds no `String`, and nothing here formats a sentence. The second stage, the
//! owned finding with its code and its words, is made outside this crate by one function, `owned`,
//! an exhaustive `match` on [`Why`] and on the enums nested in it.
//!
//! **One variant for each premise that can fail** (18.3). A variant is drawn from what was in hand,
//! not from what its sentence will print. Where 18.3's tables have an owned type, the variant here
//! has its twin: a `Term` is a value, a `Valued` a [`Typed`], a `Name` a declared thing or a binder,
//! a `Place` a span, a `Compared` a [`Differs`], a `Skeleton` a [`Label`].

use crate::judge::{Differs, Formed, Head, NotBefore};
use crate::sem::{
    Ask, Asked, Client, ClosedBy, Derived, FaceKind, Sem, Side, Stage, TypeHead, Typed, Types,
    ValueHead,
};
use crate::state::{CubeOrigin, Equation, Label, Nodes, Slot, TargetPlace};
use crate::stop::Stop;
use crate::text::{Call, CallId, ClauseId, FieldLabel, FunctionId, PatPlace, PatVar};

/// The first stage of a refusal (18.2): why, the label `f p̄` as it stood, the span of text, and a
/// clone of the context where it failed. It is boxed. `H` is the implementation's [`Sem::Here`].
pub struct Failed<T: Types, H>(Box<Whole<T, H>>);

/// What a [`Failed`] holds: 18.2's four, the live binders ([`Failed::among`]), where they stand
/// in the patterns ([`Failed::placed`]), which of them are hypotheses ([`Failed::with_hypotheses`]), which the proofs of
/// index equations ([`Failed::with_equations`]), and the nodes above ([`Failed::beneath`]).
type Whole<T, H> = (
    (Why<T>, Label<T>, <T as Types>::At, H),
    Option<Vec<<T as Types>::Var>>,
    Vec<Placed<T>>,
    Vec<Hypothesis<T>>,
    Vec<(<T as Types>::Var, <T as Types>::V)>,
    Option<Nodes<T>>,
);

/// A live binder with the pattern place at which it stands (11.1).
pub type Placed<T> = (<T as Types>::Var, PatPlace<T>);

/// A live binder that is a hypothesis, with what it is one of ([`Failed::with_hypotheses`]).
pub type Hypothesis<T> = (<T as Types>::Var, HypothesisOf<T>);

/// What a hypothesis is one of.
pub enum HypothesisOf<T: Types> {
    /// `h_z` of an `ind` node (11.6): of the field z, with the pattern place at which z stood, if at one. What stands there now,
    /// the refusal's label says.
    Field(Option<PatPlace<T>>),
    /// H, the `Below` argument of a `rec` node (11.7): the record of the hypotheses at every smaller part.
    Below,
}

impl<T: Types> Clone for HypothesisOf<T> {
    fn clone(&self) -> Self {
        match self {
            HypothesisOf::Field(place) => HypothesisOf::Field(place.clone()),
            HypothesisOf::Below => HypothesisOf::Below,
        }
    }
}

/// A [`Failed`] at an implementation's types.
pub type FailedOf<S> = Failed<<S as Sem>::T, <S as Sem>::Here>;

impl<T: Types, H> Failed<T, H> {
    /// Made where the premise fails.
    pub fn new(why: Why<T>, label: Label<T>, at: T::At, here: H) -> Failed<T, H> {
        Failed(Box::new((
            (why, label, at, here),
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
        )))
    }

    /// Remap the members the refusal names, from their place in a part of a cut block to their place
    /// in the whole block. A part of a cut block is renumbered within itself
    /// ([`crate::rec::together`]), so a refusal the part makes names the part's numbers; the error
    /// tells read the whole block's. A number no member of the part holds is left as it stands.
    pub fn remap_members(mut self, back: &[FunctionId]) -> Failed<T, H> {
        remap_the_why(&mut self.0.0.0, back);
        self
    }

    /// The refusal, with Δ's binders as they stood ([`crate::state::State::live`]). An implementation's
    /// context may hold more than `Γ ; Δ`: a binder that has left Δ, or the old binder of an entry that
    /// was bound again, under the same name. With this list `owned` prints in `Γ ; Δ` alone, so that the
    /// author's `z` is not shown as `z'`. For the words only.
    pub fn among(mut self, live: Vec<T::Var>) -> Failed<T, H> {
        self.0.1 = Some(live);
        self
    }

    /// What [`Failed::among`] was given; none where the refusal was made with no state in hand.
    pub fn live(&self) -> Option<&[T::Var]> {
        self.0.1.as_deref()
    }

    /// The refusal, with the pattern place of each live binder that stands at one
    /// ([`crate::state::State::places`]). By it `owned` says which argument of the function a variable is, or of
    /// which argument's pattern it is a part, and finds the name that the text gives it. A component that
    /// an opening in the equations made (8.2) has no slot in the label, and is found by this list alone.
    /// For the words only: nothing in this crate reads it.
    pub fn placed(mut self, places: Vec<Placed<T>>) -> Failed<T, H> {
        self.0.2 = places;
        self
    }

    /// What [`Failed::placed`] was given; empty where the refusal was made with no state in hand.
    pub fn places(&self) -> &[Placed<T>] {
        &self.0.2
    }

    /// The refusal, with those of the live binders that are a hypothesis of an `ind` node or the `Below` argument of a
    /// `rec` node ([`crate::state::State::hypotheses`]). A clause names none: its author writes the recursive call. Where a
    /// refusal's terms show one, `owned` says what it is, and does not advise to name it. For the words only: nothing in
    /// this crate reads it.
    pub fn with_hypotheses(mut self, hypotheses: Vec<Hypothesis<T>>) -> Failed<T, H> {
        self.0.3 = hypotheses;
        self
    }

    /// What [`Failed::with_hypotheses`] was given; empty where the refusal was made with no state in hand.
    pub fn hypotheses(&self) -> &[Hypothesis<T>] {
        &self.0.3
    }

    /// The refusal, with those of the live binders that are the proof of an index equation (3.6), each with its type
    /// ([`crate::state::State::equations`]). No text names one. Where a refusal's terms are stuck on one, `owned` can say what
    /// they come to with it put to `refl`, and does not advise to name it. For the words only: nothing in this crate reads it.
    pub fn with_equations(mut self, equations: Vec<(T::Var, T::V)>) -> Failed<T, H> {
        self.0.4 = equations;
        self
    }

    /// What [`Failed::with_equations`] was given; empty where the refusal was made with no state in hand.
    pub fn equations(&self) -> &[(T::Var, T::V)] {
        &self.0.4
    }

    /// The refusal, with the nodes above the state at which it was made. By them `owned` shows a hypothesis as the call whose value it is (20.7a). For the words
    /// only: nothing in this crate reads it.
    pub fn beneath(mut self, nodes: Nodes<T>) -> Failed<T, H> {
        self.0.5 = Some(nodes);
        self
    }

    /// What [`Failed::beneath`] was given; none where the refusal was made with no state in hand.
    pub fn nodes(&self) -> Option<&Nodes<T>> {
        self.0.5.as_ref()
    }

    /// Whether it is 4.8's missing case, be it a case of an absurd split that is not refuted. Asked in the second run of a
    /// refused declaration alone, where the match is refused already ([`crate::split::split`]): for the words only.
    pub fn is_a_missing_case(&self) -> bool {
        matches!(self.0.0.0, Why::MissingCase { .. })
    }

    /// Whether it is 14.5's refusal: a face that is not met.
    pub(crate) fn is_a_face_not_met(&self) -> bool {
        matches!(self.0.0.0, Why::FaceNotMet { .. })
    }

    /// Whether it is 14.4 (b)'s wall, at the cube of the case that put the equation: there nothing is named to be moved.
    pub(crate) fn is_at_the_cases_own_cube(&self) -> bool {
        matches!(&self.0.0.0, Why::Stuck(stuck)
            if matches!(&stuck.at, StuckAt::CrossesACube { to_move, .. } if to_move.is_empty()))
    }

    /// For `owned` (18.2); it gives back the implementation's own types.
    pub fn into_parts(self) -> (Why<T>, Label<T>, T::At, H) {
        self.0.0
    }
}

/// How a part of a match ends, if not with what it was to make: with a stop that nobody has yet
/// turned into a refusal (19.7), or with a refusal.
///
/// `Result<R, Ended>` says what 19.8's `Ask<Result<R, Failed>>` says, and lets `?` pass either on.
pub enum Ended<T: Types, H> {
    /// A judgment stopped, and the stop is on its way to a [`crate::stop::finish`].
    Stopped(Stop),
    /// The match is refused.
    Refused(Failed<T, H>),
}

impl<T: Types, H> From<Stop> for Ended<T, H> {
    fn from(stop: Stop) -> Self {
        Ended::Stopped(stop)
    }
}

impl<T: Types, H> From<Failed<T, H>> for Ended<T, H> {
    fn from(failed: Failed<T, H>) -> Self {
        Ended::Refused(failed)
    }
}

/// What every rule's function gives back: what it was to make, or how the match ended.
pub type Made<S, R> = Result<R, Ended<<S as Sem>::T, <S as Sem>::Here>>;

/// [`Made`] in the form of 19.8's signatures, for the functions that the elaborator calls.
pub fn as_asked<T: Types, H, R>(made: Result<R, Ended<T, H>>) -> Ask<Result<R, Failed<T, H>>> {
    match made {
        Ok(r) => Ok(Ok(r)),
        Err(Ended::Refused(failed)) => Ok(Err(failed)),
        Err(Ended::Stopped(stop)) => Err(stop),
    }
}

// ---------------------------------------------------------------------------------------------
// The structs of data that the variants share (18.3, "How the fields are written")
// ---------------------------------------------------------------------------------------------

/// An entry of the state, as a refusal tells it (18.2's `Entry`).
pub struct WhyEntry<T: Types> {
    /// Its binder; a cube's first dimension. `owned` has its name from this.
    pub var: T::Var,
    /// Its slot, if the text can name it.
    pub slot: Option<Slot>,
    /// Its type; a cube has none.
    pub ty: Option<T::V>,
    /// What kind of entry it is.
    pub kind: EntryKind,
}
copy_type!(WhyEntry);

/// The kind of an entry (18.2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntryKind {
    /// A variable.
    Variable,
    /// A hypothesis, or a `Below` argument.
    Hypothesis,
    /// An equation.
    Equation,
    /// A cube.
    Cube,
}

/// A clause, by its number and its span.
pub struct ClauseAt<T: Types> {
    /// Which.
    pub id: ClauseId,
    /// Where.
    pub at: T::At,
}
copy_type!(ClauseAt);

/// A call, by its number and its span.
pub struct CallAt<T: Types> {
    /// Which.
    pub id: CallId,
    /// Where.
    pub at: T::At,
    /// Of which function of the block: its columns are that function's, and not the caller's.
    pub of: FunctionId,
}
copy_type!(CallAt);

impl<T: Types> CallAt<T> {
    /// A call as a refusal tells it.
    pub fn of(call: &Call<T>) -> CallAt<T> {
        CallAt {
            id: call.id,
            at: call.at,
            of: call.of,
        }
    }
}

/// Why a record's pattern does not fit a record type (8.1), in the order of asking.
pub enum Misfit<T: Types> {
    /// These fields of the declared record cannot be named here, and no `..` leaves them out.
    Hidden(T::Record, Vec<T::Field>),
    /// The pattern ends in `..`, and names a field that cannot be named here.
    NamesAHiddenOne(T::Record, T::Field),
    /// A label is written twice.
    Twice(FieldLabel<T>),
    /// The type has no such field.
    NoSuchField(FieldLabel<T>),
    /// A field has no part, and no `..` stands for it.
    LeftOut(T::Field),
    /// The field takes implicit arguments, and its part is no blank.
    TakesImplicits(T::Field),
}

/// The head form of a type, as a refusal tells it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeadKind {
    /// A data type.
    Data,
    /// A record type with no declaration: a × type.
    Record,
    /// A declared record.
    DeclaredRecord,
    /// A Π.
    Pi,
    /// A path or extension type.
    Ext,
    /// A universe.
    Universe,
    /// A cubical subtype.
    Subtype,
    /// Another former.
    Former,
    /// None: stuck.
    Stuck,
}

impl<T: Types> From<&TypeHead<T>> for HeadKind {
    fn from(head: &TypeHead<T>) -> HeadKind {
        match head {
            TypeHead::Data { .. } => HeadKind::Data,
            TypeHead::Record {
                declared: Some(_), ..
            } => HeadKind::DeclaredRecord,
            TypeHead::Record { declared: None, .. } => HeadKind::Record,
            TypeHead::Pi { .. } => HeadKind::Pi,
            TypeHead::Ext { .. } => HeadKind::Ext,
            TypeHead::Universe => HeadKind::Universe,
            TypeHead::Subtype => HeadKind::Subtype,
            TypeHead::Former => HeadKind::Former,
            TypeHead::Stuck => HeadKind::Stuck,
        }
    }
}

impl<T: Types> From<&Formed<T>> for HeadKind {
    fn from(head: &Formed<T>) -> HeadKind {
        match head {
            Formed::Data { .. } => HeadKind::Data,
            Formed::Record {
                declared: Some(_), ..
            } => HeadKind::DeclaredRecord,
            Formed::Record { declared: None, .. } => HeadKind::Record,
            Formed::Pi { .. } => HeadKind::Pi,
            Formed::Ext { .. } => HeadKind::Ext,
            Formed::Universe => HeadKind::Universe,
            Formed::Subtype => HeadKind::Subtype,
            Formed::Former => HeadKind::Former,
        }
    }
}

/// The head form of a value, as a refusal tells it (`NoStep`'s two sides).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ValueKind {
    /// A point constructor.
    Con,
    /// A path constructor.
    PathCon,
    /// A live variable of Δ.
    Variable,
    /// A component of one.
    Component,
    /// Anything else.
    Other,
}

impl<T: Types> From<&Head<T>> for ValueKind {
    fn from(head: &Head<T>) -> ValueKind {
        match head {
            Head::Con { .. } => ValueKind::Con,
            Head::Variable(_) => ValueKind::Variable,
            Head::Component { .. } => ValueKind::Component,
            Head::Other => ValueKind::Other,
        }
    }
}

impl<T: Types> From<&ValueHead<T>> for ValueKind {
    fn from(head: &ValueHead<T>) -> ValueKind {
        match head {
            ValueHead::Con { .. } => ValueKind::Con,
            ValueHead::PathCon { .. } => ValueKind::PathCon,
            ValueHead::Variable(_) => ValueKind::Variable,
            ValueHead::Component { .. } => ValueKind::Component,
            ValueHead::Other => ValueKind::Other,
        }
    }
}

/// Where an equation arose (18.3, section 7's `arose`).
pub enum Arose<T: Types> {
    /// A split's case (5.2).
    Split,
    /// A `rec` node (11.7).
    RecNode,
    /// An opening in the equations, with the component's path (8.2).
    Opening(Vec<T::Field>),
    /// A local `elim` (12.2, 12.3).
    LocalElim,
    /// The statement of a clause (13.4).
    Statement,
}

/// What is near a stuck equation: for the words only (18.3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Near {
    /// The two sides are one variable, or one component of one: deletion, which is not taken
    /// (7.10). Known in the first run.
    TheSidesAreOne,
    /// A head constructor on each side, at an indexed family (7.3).
    HeadsAtAnIndexedFamily,
    /// A head constructor on each side, at a type with path constructors (14.7).
    HeadsAtPathConstructors,
    /// A cycle at no live variable of Δ (7.4).
    ACycleAtNoLiveVariable,
    /// The sides convert (7.10).
    TheSidesConvert,
}

/// What 15.6 has not designed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Undesigned {
    /// A proof `[φ]` among the binders that the match would bring into Δ (3.8): refused at the root, whether
    /// or not its face can hold, and whether or not the tree has a split. No binder is made, so there is no entry.
    Proof,
    /// 11.8, 4: a call is to be served at a recursion node whose Δᵍ holds an entry that STAYS (a variable
    /// at a pretype; a dimension that 15.3's rider keeps). `f r̄` is a function of all of Δᵍ, and the
    /// hypothesis is not: it was stated with that entry left where it stood. Told at the call's span, with
    /// the entry.
    BroughtInThatStays,
}

/// What a call does at a place (11.2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Descent {
    /// It descends.
    Descends,
    /// It repeats.
    Repeats,
    /// Neither.
    Neither,
}

/// `NotStructural`'s row for a variable of the root's Δ, or a field on the path (18.3).
pub struct Column<T: Types> {
    /// The place.
    pub place: PatPlace<T>,
    /// What the call does there.
    pub does: Descent,
    /// Where it descends there: another call that does neither there. Sought in the second run.
    pub barred_by: Option<CallAt<T>>,
}

/// A recursion candidate that was passed over, with its reason (11.3, 3).
pub struct Passed<T: Types> {
    /// The candidate.
    pub candidate: WhyEntry<T>,
    /// Why.
    pub why: PassedWhy,
}

/// Why a recursion candidate was passed over (11.3, 3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PassedWhy {
    /// Its type has no head form at a data type.
    NoHeadForm,
    /// It is not the node's split variable, and its type has no `Below`.
    NoBelow(ClosedBy),
}

/// Why a column of a member of a block cannot be its recursion variable, whatever the block's calls do (11.9.2, 1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bar {
    /// No clause of the member writes a constructor there.
    NoConstructor,
    /// Its type's head form is no data type's.
    NoDataType,
    /// Its type has no `Below`, and it is not the leftmost column at which every clause of the member writes a constructor.
    NoBelow {
        /// Why the type has none.
        closed_by: ClosedBy,
        /// Whether every clause writes a constructor there: then another such column stands before it.
        in_every_clause: bool,
    },
}

/// A column at which some clause of a member writes a constructor, with what bars it (11.9.2, 3).
pub struct Barred<T: Types> {
    /// The column.
    pub place: PatPlace<T>,
    /// What bars it.
    pub bar: Bar,
}

/// A pair of columns between which a call of a block descends (11.9.1).
pub struct Across<T: Types> {
    /// The caller's column.
    pub from: PatPlace<T>,
    /// What bars it, if anything does.
    pub from_barred: Option<Bar>,
    /// The callee's column, from 0.
    pub to: u32,
    /// What bars that one.
    pub to_barred: Option<Bar>,
}

/// A call of a block, with every pair of columns between which it descends (11.9.2, 3).
pub struct Pulls<T: Types> {
    /// The call.
    pub call: CallAt<T>,
    /// The member in whose clause it stands.
    pub caller: FunctionId,
    /// Where it descends. "A proper part" is read at the column's data type where that is in hand, and else at the data type of
    /// some candidate of the pattern's name.
    pub descends: Vec<Across<T>>,
}

/// Why the reach starts where it does (11.5).
pub enum ReachStart<T: Types> {
    /// A call that counts does not repeat at this place: it WRITES something other than the entry's own variable
    /// there (11.2 reads a call's text).
    Call {
        /// The call.
        call: CallAt<T>,
        /// The place.
        place: PatPlace<T>,
        /// Whether the type of the entry at that place has one element: then what the call writes there converts
        /// with the entry, and to write the variable is the remedy. For the words alone: sought in the second
        /// run of a refused declaration ([`crate::sem::Sem::seeking`]), false in the first; no decision of the match depends on it.
        one_element: bool,
    },
    /// An index's leaf names the entry: the index, and the path to the leaf.
    Index(TargetPlace<T>),
    /// In a block of functions the reach is all of Δ₁ (11.9).
    Block,
}

impl<T: Types> Clone for ReachStart<T> {
    fn clone(&self) -> Self {
        match self {
            ReachStart::Call {
                call,
                place,
                one_element,
            } => ReachStart::Call {
                call: *call,
                place: place.clone(),
                one_element: *one_element,
            },
            ReachStart::Index(place) => ReachStart::Index(place.clone()),
            ReachStart::Block => ReachStart::Block,
        }
    }
}

/// What a function type has where 12.2 wants a term's binder at a data type ([`Why::GoalHasNoArgument`]).
pub enum NoArgument<T: Types> {
    /// No binder: what is left of the type after the implicit binders, and its head form.
    None {
        /// What is left.
        rest: T::V,
        /// Its head form.
        head: HeadKind,
    },
    /// A dimension's binder.
    Dimension,
    /// A cofibration's.
    Cofibration,
    /// A proof's.
    Proof,
    /// A term's binder, at a type that is no data type.
    AtNoDataType {
        /// The type.
        ty: T::V,
        /// Its head form.
        head: HeadKind,
    },
}

/// Which premise of 11.9 failed.
pub enum MutualWhy<T: Types> {
    /// The recursion variables' sorts are of one signature.
    Signature,
    /// Their parameters convert. With the first member whose parameter is another than the first member's.
    Parameters(Differs<T>, FunctionId),
    /// Their level arguments are the same.
    LevelArguments,
    /// The parameter at this position is read alike in every member.
    ParameterKinds {
        /// The position, from 0.
        position: u32,
        /// In some member it is of no kind at all.
        cannot_be_shared: bool,
    },
    /// Each entry that stays is shared.
    Stays(WhyEntry<T>),
    /// The members' goals stand in one universe.
    Universes {
        /// The first member whose goal stands in another than the first member's.
        differs: FunctionId,
        /// The first member.
        first: FunctionId,
    },
}

/// The invariants of 3.9.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Invariant {
    /// (i) Γ , Δ is a well-typed telescope and G a type over it.
    Telescope,
    /// (ii) No value in the state names a variable that has left Δ.
    NamesWhatHasLeft,
    /// (iii) Every slot's value has its slot's type.
    Slots,
    /// (iv) Δ's order is the order in which the emitted term binds. No check makes this one: it is a
    /// property of the emitting code.
    Order,
}

/// 14.5: at which face of a cube, or of a copy, the body does not meet what is demanded. (14.9's overlap of two
/// visits is the elaborator's to check: a visit under a disjunction is no work of this crate's.)
pub struct FaceAt<T: Types> {
    /// What the cube came from.
    pub cube: CubeOrigin<T>,
    /// Whether it is a copy, and which rule bound it again.
    pub copy_of: Option<Asked>,
    /// The face.
    pub face: T::Cof,
    /// The kind of the face (14.1).
    pub kind: FaceKind<T>,
}

/// Remap every member number in `why`, from a part of a cut block's numbering to the whole block's.
/// [`Failed::remap_members`] calls it.
fn remap_the_why<T: Types>(why: &mut Why<T>, back: &[FunctionId]) {
    let home = |id: FunctionId| back.get(id.0 as usize).copied().unwrap_or(id);
    match why {
        Why::ArgumentOfACallAtNoRecord { call, .. } => call.of = home(call.of),
        Why::NotStructural { call, columns, .. } => {
            call.of = home(call.of);
            for column in columns {
                if let Some(barred_by) = &mut column.barred_by {
                    barred_by.of = home(barred_by.of);
                }
            }
        }
        Why::NoBelow { call, .. } => call.of = home(call.of),
        Why::CallHasNoHead { call, .. } => call.of = home(call.of),
        Why::CallDiffers { call, .. } => call.of = home(call.of),
        Why::CallsEquationFails { call, .. } => call.of = home(call.of),
        Why::HypothesisBlank { call, .. } => call.of = home(call.of),
        Why::NoRecursionVariable { member, .. } => *member = home(*member),
        Why::NoChoiceServes { calls, .. } => {
            for pulls in calls {
                pulls.caller = home(pulls.caller);
                pulls.call.of = home(pulls.call.of);
            }
        }
        Why::MutualBlock { members, which, .. } => {
            for member in members {
                *member = home(*member);
            }
            match which {
                MutualWhy::Parameters(_, member) => *member = home(*member),
                MutualWhy::Universes { differs, first } => {
                    *differs = home(*differs);
                    *first = home(*first);
                }
                _ => {}
            }
        }
        Why::ParametersInTheReach {
            starts_there_for, ..
        }
        | Why::ReachNotMovable {
            starts_there_for, ..
        } => {
            if let ReachStart::Call { call, .. } = starts_there_for {
                call.of = home(call.of);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// 18.3: the enum
// ---------------------------------------------------------------------------------------------

/// Why a match was not admitted: one variant for each premise that can fail (18.3), and five for
/// the ends at which no premise said no.
pub enum Why<T: Types> {
    // ---- section 4: the tree
    /// 4.1, 3.8: the clauses have one number of patterns, and the declared type has that many
    /// binders.
    Arity {
        /// The clauses.
        clauses: Vec<ClauseAt<T>>,
        /// How many explicit patterns each has.
        counts: Vec<u32>,
        /// Where the clauses agree and the declared type is too short: how many explicit binders
        /// it has, and the type that is left after them, which is no function type.
        declared: Option<(u32, T::V)>,
    },
    /// 3.8, 14.1 (b): the clauses write patterns for all the dimensions of an extension type in the declared type, or for none.
    TooFewDimensions {
        /// The clauses.
        clauses: Vec<ClauseAt<T>>,
        /// For how many of its dimensions each writes a pattern.
        writes: u32,
        /// How many it has.
        dimensions: u32,
        /// The extension type: what is left of the declared type after the binders before it.
        left: T::V,
    },
    /// 4.1: a variable occurs once on a left-hand side.
    NonLinear {
        /// The variable.
        variable: PatVar,
        /// Where it occurs.
        places: Vec<T::At>,
    },
    /// 4.1: a clause names no hypothesis.
    Scope {
        /// The name; none where the text has a blank for it.
        named: Option<PatVar>,
        /// Where.
        place: T::At,
    },
    /// 4.4: a clause takes the one case in which later clauses are alive.
    Overlap {
        /// It, and they.
        clauses: Vec<ClauseAt<T>>,
        /// Its names, each with the type of its slot, and whether another clause has a constructor there.
        names: Vec<(PatVar, T::V, bool)>,
        /// The index in `clauses` from which each covers all that it writes: none of those is a copy, and no clause above them is still open, which could make one a copy.
        whole_from: usize,
    },
    /// 4.9: a clause went to several cases, and came to a leaf in none.
    CoversNothing {
        /// It.
        clause: ClauseAt<T>,
    },
    /// 4.5: some column qualifies.
    NotExactSplit {
        /// The first clause's leftmost open column: a tuple stands there beside a constructor.
        column: u32,
        /// The clauses with a constructor there.
        with_a_constructor: Vec<ClauseAt<T>>,
        /// The clauses with a variable there.
        with_a_variable: Vec<ClauseAt<T>>,
        /// The clauses that are alive and have neither: a tuple pattern.
        with_a_tuple: Vec<ClauseAt<T>>,
    },
    /// 4.6; 13.3, 3: the pattern's constructor is one of X's (18.7).
    WrongConstructor {
        /// The candidates that scope checking found for the pattern's name: none is X's.
        candidates: Vec<T::Con>,
        /// The pattern.
        place: T::At,
        /// X.
        family: T::Sort,
        /// The type that is matched on, `X p̄ ū` or what computes to it. For the refusal's words alone: the pattern is refused from the type's head (18.7).
        ty: T::V,
    },
    /// 12.1: with a motive for each type of a signature, a case's name stands for a constructor of one of them.
    ConstructorOfTwoTypes {
        /// A candidate at each of the first two types that have one.
        candidates: [T::Con; 2],
        /// The pattern.
        place: T::At,
    },
    /// 4.6: a pattern writes as many explicit arguments as c has explicit fields and dimensions.
    ConstructorArity {
        /// c.
        constructor: T::Con,
        /// How many the pattern writes.
        found: u32,
        /// How many explicit fields c has.
        fields: u32,
        /// How many dimensions c has: a pattern writes one for each, after the fields'.
        dimensions: u32,
        /// The pattern.
        place: T::At,
    },
    /// 4.6: `{z = p}` names an implicit field of c.
    NoSuchField {
        /// c.
        constructor: T::Con,
        /// The name's span.
        name: T::At,
        /// The pattern.
        place: T::At,
    },
    /// 4.6: `{z = p}` names an implicit field of c that no earlier pattern of this constructor pattern has taken.
    FieldNamedAgain {
        /// c.
        constructor: T::Con,
        /// The field's position among c's declared fields.
        field: usize,
        /// The name's span.
        name: T::At,
        /// The pattern.
        place: T::At,
    },
    /// 4.6: `{z = p}` stands where the type's order has z: after the explicit patterns that come before z's field in c's
    /// type, and before the next. A rule of the surface, read off the text and the declaration alone.
    NamedOutOfOrder {
        /// c.
        constructor: T::Con,
        /// The name's span.
        name: T::At,
        /// The pattern.
        place: T::At,
        /// Whether z's field comes EARLIER in c's type than the patterns before the name reach; otherwise it comes
        /// after c's next explicit field.
        too_late: bool,
    },
    /// 4.7, row 7; 12.5: a constructor pattern's slot holds a live variable or a value with a head
    /// constructor.
    Inaccessible {
        /// The slot's value and type.
        slot: Typed<T::V>,
        /// The pattern.
        pattern: T::At,
    },
    /// 4.8; 12.2: a case that no clause reaches is refuted by its own equations; at an absurd
    /// clause, every case is. The clause skeleton is the refusal's label.
    MissingCase {
        /// Δ at the case's end.
        state: Vec<WhyEntry<T>>,
        /// Whether it is a case of an absurd split.
        absurd: bool,
    },
    /// 12.1: under a written motive there is a case for each constructor.
    CaseLeftOut {
        /// X.
        family: T::Sort,
        /// The constructors with no case.
        left_out: Vec<T::Con>,
    },
    /// 4.9: a written clause's case is not refuted, and 4.7 has not dropped the clause from every
    /// case.
    Unreachable {
        /// The clause.
        clause: ClauseAt<T>,
        /// The label at the case.
        case: Box<Label<T>>,
        /// The refuting equation, where one refuted the case.
        refuted_by: Option<Box<Equation<T>>>,
        /// The step that refuted it.
        step: Option<Asked>,
        /// The slots' values by which 4.7's row 4 dropped it.
        dropped_by: Vec<Typed<T::V>>,
    },

    // ---- sections 5, 8, 14, 15: a split, an opening
    /// 5.1; 12.1; 13.3, 3: T has head form `X ps ē`.
    NotData {
        /// x; nothing where the scrutinee is no variable of Δ (12.1, 13.3).
        x: Option<WhyEntry<T>>,
        /// The scrutinee with T.
        scrutinee: Typed<T::V>,
        /// The pattern.
        pattern: T::At,
        /// What head form T has.
        head: HeadKind,
    },
    /// 8.1; 4.7, row 2; 13.3, 4: T's head form is a record type.
    ExpectedRecord {
        /// x; at an indirect slot, nothing.
        x: Option<WhyEntry<T>>,
        /// The slot's value and type.
        slot: Typed<T::V>,
        /// The pattern.
        pattern: T::At,
        /// What head form T has.
        head: HeadKind,
        /// It is a record's pattern, and no tuple.
        labeled: bool,
    },
    /// 8.1; 4.7, row 2; 13.3, 4: a record's pattern names each field of T once, or with `..` at most once, where it may.
    LabelsDoNotFit {
        /// The slot's value and type.
        slot: Typed<T::V>,
        /// The label, or the pattern if no label is at fault.
        pattern: T::At,
        /// T's fields.
        fields: Vec<T::Field>,
        /// What is wrong.
        misfit: Misfit<T>,
    },
    /// 11.8, 2: going down a call's argument along the path at which the call descends, at a step `.k` the value's type has a
    /// record type with a field k for its head form.
    ArgumentOfACallAtNoRecord {
        /// The call.
        call: CallAt<T>,
        /// The value that is come to, and its type.
        value: Typed<T::V>,
        /// What head form the type has.
        head: HeadKind,
    },
    /// 8.1; 4.7, row 2; 13.3, 4: of the pattern's arity.
    TupleArity {
        /// x; at an indirect slot, nothing.
        x: Option<WhyEntry<T>>,
        /// The slot's value and type.
        slot: Typed<T::V>,
        /// The pattern.
        pattern: T::At,
        /// The pattern's arity.
        found: u32,
        /// The record's.
        wanted: u32,
    },
    /// 5.1; 15.4: G is a Kan type.
    GoalIsAPretype {
        /// G.
        goal: T::V,
        /// The node that asked.
        node: Asked,
    },
    /// 5.1, 8.1, 11.5, 14.6, all by 15.2: the type of an entry that stays lives before the variable
    /// in hand. Within the equations the same premise is [`StuckAt::Stays`].
    StaysOver {
        /// The entry that stays.
        entry: WhyEntry<T>,
        /// The no; which rule asked is its `by`.
        not_before: Box<NotBefore<T>>,
    },
    /// 14.4 (a): every face of every cube before x is a neighbor's, or the split can go into the cube's type.
    SplitInsideACube {
        /// x.
        x: WhyEntry<T>,
        /// What the cube came from.
        cube: CubeOrigin<T>,
        /// The face.
        face: T::Cof,
        /// Its kind.
        kind: FaceKind<T>,
    },
    /// 15.5 (a): at an entry at a pretype a clause writes a variable or a blank.
    PatternAtAPretype {
        /// The pattern.
        pattern: T::At,
        /// The entry.
        entry: WhyEntry<T>,
    },
    /// 3.8, 15.6: a proof that would come into Δ; 11.8, 4.
    NotDesigned {
        /// The entry; none at [`Undesigned::Proof`], where no binder is made.
        entry: Option<WhyEntry<T>>,
        /// Which it is.
        what: Undesigned,
    },

    // ---- section 7: the equations
    /// 7.8: an equation is stuck.
    Stuck(Box<Stuck<T>>),

    // ---- section 11: recursion
    /// 11.3, 6; 12.6: no call is left at a leaf. 11.9.2, 3: no call of a block descends nowhere.
    NotStructural {
        /// The call.
        call: CallAt<T>,
        /// For each variable of the root's Δ and each field on the path, what the call does there. Of a call in another clause than the
        /// leaf's: for each column at which that clause writes a constructor. In a block's refusal (11.9.2, 3): at which some clause of the caller does.
        columns: Vec<Column<T>>,
        /// The candidates that were passed over.
        passed: Vec<Passed<T>>,
        /// Whether the call names a [`crate::text::CallArg::Local`].
        bound_by_a_local_elim: bool,
    },
    /// 11.4: depth one at a type with no `Below`.
    NoBelow {
        /// The call.
        call: CallAt<T>,
        /// The pattern at whose place it descends.
        pattern: T::At,
        /// How deep.
        depth: u32,
        /// X.
        family: T::Sort,
        /// Why X has none.
        closed_by: ClosedBy,
    },
    /// 11.5, 1: `ps` lives before the reach's first entry e₀.
    ParametersInTheReach {
        /// y.
        y: WhyEntry<T>,
        /// e₀.
        first_of_the_reach: WhyEntry<T>,
        /// Why the reach starts there.
        starts_there_for: ReachStart<T>,
        /// Which parameter, from 0.
        parameter: u32,
        /// The no.
        not_before: Box<NotBefore<T>>,
    },
    /// 11.5, 2; 14.8: every entry of Σ can be bound again.
    ReachNotMovable {
        /// Why the reach starts at e₀: the call and the place, or the index and the path to its leaf.
        starts_there_for: ReachStart<T>,
        /// y.
        y: WhyEntry<T>,
        /// e₀.
        first_of_the_reach: WhyEntry<T>,
        /// The entry at a pretype, or the cube.
        entry: WhyEntry<T>,
    },
    /// 11.5, the indices, 5: an index leaf is fixed or a variable.
    IndexLeaf {
        /// y.
        y: WhyEntry<T>,
        /// The index and the path to the leaf.
        path: TargetPlace<T>,
        /// The leaf.
        leaf: Typed<T::V>,
    },
    /// 11.8, 2: the head form along a path.
    CallHasNoHead {
        /// The call.
        call: CallAt<T>,
        /// The column and the path so far.
        path: PatPlace<T>,
        /// The value there.
        value: Typed<T::V>,
        /// The constructor that the path wants.
        wanted: T::Con,
    },
    /// 11.8, 3: `rⱼ ≡ pⱼ[θ]` at an entry left in place.
    CallDiffers {
        /// The call.
        call: CallAt<T>,
        /// The column j; or a place inside it, at which the call has a blank.
        place: PatPlace<T>,
        /// rⱼ first, being the text's (19.3); then `pⱼ[θ]`.
        differs: Differs<T>,
        /// Whether the call writes a blank there.
        blank: bool,
        /// It is a node above that keeps it (11.8, 6).
        above: bool,
    },
    /// 11.8, 5; 12.4: a `refl` of the call; the type of an argument.
    CallsEquationFails {
        /// The call, or the named hypothesis.
        call: CallAt<T>,
        /// The equation's position.
        position: u32,
        /// Where it is the type of what the call has at a place: that place. Then `position` is not told.
        type_at: Option<PatPlace<T>>,
        /// The two sides.
        differs: Differs<T>,
        /// The columns of Σ at which the call repeats: what to write out.
        to_write_out: Vec<u32>,
    },
    /// 11.9.2, 3: a member has no column that could be its recursion variable, whatever the block's calls do.
    NoRecursionVariable {
        /// The member.
        member: FunctionId,
        /// The columns at which some clause of it writes a constructor, each with what bars it. None: no clause writes one.
        barred: Vec<Barred<T>>,
        /// Whether a clause of the member calls a function of the block.
        calls: bool,
        /// Whether a clause of another member calls it.
        called: bool,
    },
    /// 11.9.2, 3: a smallest set of the block's calls that no choice of recursion variables serves.
    NoChoiceServes {
        /// The calls, in the text's order. The refusal stands at the first.
        calls: Vec<Pulls<T>>,
    },
    /// 11.9: sorts of one signature; parameters that convert; at most one member on a sort with a path constructor.
    MutualBlock {
        /// The block's functions.
        members: Vec<FunctionId>,
        /// Their recursion variables.
        variables: Vec<WhyEntry<T>>,
        /// Which premise.
        which: MutualWhy<T>,
    },

    // ---- section 12: the local elim
    /// 12.2, 12.3: the form has an expected type. The form's span is the refusal's.
    NoExpectedType,
    /// 12.2: G's head form is a Π over a data type.
    GoalIsNoFunction {
        /// G.
        goal: T::V,
        /// Its head form.
        head: HeadKind,
    },
    /// 12.2: after its implicit binders, G binds a term at a data type.
    GoalHasNoArgument {
        /// G, which is a Π.
        goal: T::V,
        /// What stands where that binder is wanted.
        lacks: NoArgument<T>,
    },
    /// 12.4: `(r → h)` stands on a field of the case's own constructor.
    HypothesisOnANestedPattern {
        /// h.
        named: PatVar,
        /// The pattern.
        pattern: T::At,
    },
    /// 12.4: on a recursive field.
    HypothesisOfNoRecursiveField {
        /// h.
        named: PatVar,
        /// The field.
        field: WhyEntry<T>,
    },
    /// 12.4, under ONE written motive at a `mutual` family: the field is of ANOTHER sort of the signature, for which no
    /// motive is written: its motive is the constant `Unit`, so there is no hypothesis to name.
    HypothesisWhereNoMotiveIsWritten {
        /// h.
        named: PatVar,
        /// The field.
        field: WhyEntry<T>,
    },
    /// 12.4: a blank is decided. `(r → h)` is the call `λ w̄. self {_ …} (r w̄)`, with a blank at every binder
    /// that the form opens (12.2), and the field's type is to decide each, by forced solutions only.
    /// (Made by elim.rs, `the_blanks`.)
    HypothesisBlank {
        /// The name, as the call that the text lists for it.
        call: CallAt<T>,
        /// The opened binder's column: the first whose blank is still open.
        column: u32,
        /// r, with its type.
        field: Typed<T::V>,
        /// T: the type that the form gives what it matches on, with the blanks in it.
        wanted: T::V,
    },

    // ---- sections 13 and 14: the statement of a clause; faces
    /// 13.7: the clause holds. Whether it is the text's fault or antt's is 13.9's. **It holds no token of a
    /// "no":** this crate has not compared the two sides. The KERNEL does, once the function is admitted, and by then
    /// the scope of Λ's binders has ended; so the refusal is made beforehand, where its values can be read back,
    /// and is told only if the kernel says no ([`crate::sem::Sem::to_confirm`]).
    ClauseNotConfirmed {
        /// The clause.
        clause: ClauseAt<T>,
        /// Λ.
        over: Vec<WhyEntry<T>>,
        /// The statement's left side, `f p̄σ`.
        left: T::V,
        /// Its right side, the body's: `E[σ̂]`.
        right: T::V,
        /// The type at which the two are stated to be one.
        ty: T::V,
    },
    /// 14.5: the tree has at a face the value that is demanded there.
    FaceNotMet {
        /// Which face, of which cube.
        at: FaceAt<T>,
        /// The body's value first, being the text's (19.3), then the face's.
        differs: Differs<T>,
        /// `Δc⁺ , ī`.
        entries: Vec<WhyEntry<T>>,
    },

    // ---- no premise said no
    /// A judgment still waits on a metavariable when the waiting ends (2.11, 16.5): refused.
    WaitsOn {
        /// The metavariable.
        meta: T::Meta,
        /// The rule and premise that was being asked.
        asked: Asked,
        /// The values asked about.
        values: Vec<Typed<T::V>>,
        /// At a face check (14.5), the face: the values are typed under it alone.
        under: Option<T::Cof>,
    },
    /// A limit was met (18.5): could not tell.
    Limit {
        /// Which.
        limit: T::Limit,
        /// The rule and premise that was being asked.
        asked: Asked,
        /// In section 13, the stage at work.
        stage: Option<Stage>,
    },
    /// The run rests on a declaration whose derived definitions were refused (18.6): skipped.
    RestsOn {
        /// The declaration.
        sort: T::Sort,
        /// What was wanted of it.
        wanted: Derived<T>,
        /// The rule and premise that was being asked.
        asked: Asked,
    },
    /// antt's own failure (18.4).
    Internal(Fault<T>),
    /// The elaborator refused something outside this crate, a clause's body say (9.7, 13.6). The
    /// refusal is its own and lies with the implementation: `owned` gives that one back.
    RefusedOutside,
}

impl<T: Types> Why<T> {
    /// The variant's name in this crate, for a test's line or a log; at [`Why::Stuck`] and [`Why::Internal`], the inner arm's
    /// name follows after a dot. It is no code: a code is written out at the owned variant, and is never
    /// made from a Rust name (18.3, rule C, 1).
    pub fn name(&self) -> &'static str {
        match self {
            Why::Arity { .. } => "Arity",
            Why::TooFewDimensions { .. } => "TooFewDimensions",
            Why::NonLinear { .. } => "NonLinear",
            Why::Scope { .. } => "Scope",
            Why::Overlap { .. } => "Overlap",
            Why::CoversNothing { .. } => "CoversNothing",
            Why::NotExactSplit { .. } => "NotExactSplit",
            Why::WrongConstructor { .. } => "WrongConstructor",
            Why::ConstructorOfTwoTypes { .. } => "ConstructorOfTwoTypes",
            Why::ConstructorArity { .. } => "ConstructorArity",
            Why::NoSuchField { .. } => "NoSuchField",
            Why::FieldNamedAgain { .. } => "FieldNamedAgain",
            Why::NamedOutOfOrder { .. } => "NamedOutOfOrder",
            Why::Inaccessible { .. } => "Inaccessible",
            Why::MissingCase { .. } => "MissingCase",
            Why::CaseLeftOut { .. } => "CaseLeftOut",
            Why::Unreachable { .. } => "Unreachable",
            Why::NotData { .. } => "NotData",
            Why::ExpectedRecord { .. } => "ExpectedRecord",
            Why::LabelsDoNotFit { .. } => "LabelsDoNotFit",
            Why::ArgumentOfACallAtNoRecord { .. } => "ArgumentOfACallAtNoRecord",
            Why::TupleArity { .. } => "TupleArity",
            Why::GoalIsAPretype { .. } => "GoalIsAPretype",
            Why::StaysOver { .. } => "StaysOver",
            Why::SplitInsideACube { .. } => "SplitInsideACube",
            Why::PatternAtAPretype { .. } => "PatternAtAPretype",
            Why::NotDesigned { .. } => "NotDesigned",
            Why::NotStructural { .. } => "NotStructural",
            Why::NoBelow { .. } => "NoBelow",
            Why::ParametersInTheReach { .. } => "ParametersInTheReach",
            Why::ReachNotMovable { .. } => "ReachNotMovable",
            Why::IndexLeaf { .. } => "IndexLeaf",
            Why::CallHasNoHead { .. } => "CallHasNoHead",
            Why::CallDiffers { .. } => "CallDiffers",
            Why::CallsEquationFails { .. } => "CallsEquationFails",
            Why::NoRecursionVariable { .. } => "NoRecursionVariable",
            Why::NoChoiceServes { .. } => "NoChoiceServes",
            Why::MutualBlock { .. } => "MutualBlock",
            Why::NoExpectedType => "NoExpectedType",
            Why::GoalIsNoFunction { .. } => "GoalIsNoFunction",
            Why::GoalHasNoArgument { .. } => "GoalHasNoArgument",
            Why::HypothesisOnANestedPattern { .. } => "HypothesisOnANestedPattern",
            Why::HypothesisOfNoRecursiveField { .. } => "HypothesisOfNoRecursiveField",
            Why::HypothesisWhereNoMotiveIsWritten { .. } => "HypothesisWhereNoMotiveIsWritten",
            Why::HypothesisBlank { .. } => "HypothesisBlank",
            Why::ClauseNotConfirmed { .. } => "ClauseNotConfirmed",
            Why::FaceNotMet { .. } => "FaceNotMet",
            Why::WaitsOn { .. } => "WaitsOn",
            Why::Limit { .. } => "Limit",
            Why::RestsOn { .. } => "RestsOn",
            Why::RefusedOutside => "RefusedOutside",
            Why::Stuck(stuck) => match stuck.at {
                StuckAt::Stays { .. } => "Stuck.Stays",
                StuckAt::Field { .. } => "Stuck.Field",
                StuckAt::LeftOut { .. } => "Stuck.LeftOut",
                StuckAt::CrossesACube { .. } => "Stuck.CrossesACube",
                StuckAt::BinderType { .. } => "Stuck.BinderType",
                StuckAt::BinderCrossing { .. } => "Stuck.BinderCrossing",
                StuckAt::ASideMayBecomeAVariable { .. } => "Stuck.ASideMayBecomeAVariable",
                StuckAt::NoStep { .. } => "Stuck.NoStep",
            },
            Why::Internal(fault) => match fault {
                Fault::KernelRefused { .. } => "Internal.KernelRefused",
                Fault::StateBroken { .. } => "Internal.StateBroken",
                Fault::NoWitness { .. } => "Internal.NoWitness",
                Fault::WitnessNames { .. } => "Internal.WitnessNames",
                Fault::WitnessDiffers(_) => "Internal.WitnessDiffers",
                Fault::IllTypedToAJudgment { .. } => "Internal.IllTypedToAJudgment",
                Fault::DerivedLacks { .. } => "Internal.DerivedLacks",
                Fault::WalkAndTreeDiffer { .. } => "Internal.WalkAndTreeDiffer",
                Fault::LeafDiffers { .. } => "Internal.LeafDiffers",
                Fault::NothingStopped => "Internal.NothingStopped",
            },
        }
    }
}

/// A stuck equation (7.8; 18.3, section 7): the fields that every arm has, and the arm.
pub struct Stuck<T: Types> {
    /// T, the two sides by name, the place, the index position that it descends from.
    pub equation: Equation<T>,
    /// The case's constructor; none at a `rec` node's equation, where no case is in hand (11.7).
    pub constructor: Option<T::Con>,
    /// The span of the split, or of the node.
    pub split: T::At,
    /// Where the equation arose.
    pub arose: Arose<T>,
    /// w or f, if one was chosen.
    pub chosen: Option<WhyEntry<T>>,
    /// T's head form is a record type with a field: a variable there is solved whole, so its parts, declared as arguments of
    /// their own, could go where it cannot. For the advice.
    pub at_a_record: bool,
    /// The variables at record types that EARLIER equations of this run have solved whole, in that order, each as it stood when
    /// it was solved; they are live no more. A whole solution leaves the constructor's fields where they stand, and a later equation
    /// can be stuck on their order, where the tuple pattern for such a variable, or its parts as arguments, would go by fields
    /// (21.2.72b). For the advice.
    pub solved_whole: Vec<WhyEntry<T>>,
    /// The step and the premise that said no.
    pub at: StuckAt<T>,
}

/// The step and the premise at which an equation is stuck (18.3). Each arm has a code of its own.
pub enum StuckAt<T: Types> {
    /// 15.2, asked at any step: the type of what stays lives before the variable in hand.
    Stays {
        /// The entry that stays.
        entry: WhyEntry<T>,
        /// The no; the step is its `by`.
        not_before: Box<NotBefore<T>>,
    },
    /// 7.5, case 2: T lives before f; u lives before f, or does but for Σ°.
    Field {
        /// The no, of the type or of the value.
        not_before: Box<NotBefore<T>>,
        /// [`Near::TheSidesAreOne`], where the scrutinee's side is the field itself (`m ≗ m` at a bare
        /// place): "no refusal says 'declare a before a'".
        near: Option<Near>,
    },
    /// 6.3, asked at 7.5 and 7.6: the type of each entry that the step leaves out lives before w.
    LeftOut {
        /// The entry that is left out.
        entry: WhyEntry<T>,
        /// The no.
        not_before: Box<NotBefore<T>>,
    },
    /// 7.5, 7.6, 8.2; 14.4 (b): no cube with a face stands between the equation in hand and the
    /// variable that the step solves or opens.
    CrossesACube {
        /// That variable.
        variable: WhyEntry<T>,
        /// What the cube came from.
        cube: CubeOrigin<T>,
        /// What could be moved: the indexed argument first (14.4's remedies). Empty at the case's own cube.
        to_move: Vec<WhyEntry<T>>,
    },
    /// 7.6, 3: T lives before w.
    BinderType {
        /// The no.
        not_before: Box<NotBefore<T>>,
    },
    /// 7.6, 4: the other side lives before w: a *crossing*.
    BinderCrossing {
        /// The no.
        not_before: Box<NotBefore<T>>,
        /// [`Near::TheSidesAreOne`], where the other side is w itself.
        near: Option<Near>,
    },
    /// 7.2b: T is a record type, no side is a candidate, and a side is not shut (2.3e): at an instance it could be a live
    /// variable, or a component of one, which Binder would solve whole.
    ASideMayBecomeAVariable {
        /// The side: the target's is asked first.
        side: Side,
        /// A live variable that no part of the side rules out; where more than one is left, the first in Δ's order.
        could_be: WhyEntry<T>,
        /// The first part of the side that an instance can change, at its type; none if every part names `could_be`.
        part: Option<Typed<T::V>>,
    },
    /// 7.1 to 7.7: no step's guard said yes.
    NoStep {
        /// T's head form.
        ty_head: HeadKind,
        /// v's.
        target_head: ValueKind,
        /// u's.
        scrutinee_head: ValueKind,
        /// Sought in the second run (18.2).
        near: Option<Near>,
    },
}

// ---------------------------------------------------------------------------------------------
// 18.4: what is an internal error
// ---------------------------------------------------------------------------------------------

/// antt's own failures (18.4): each shown by one text, and none told as the text's fault.
pub enum Fault<T: Types> {
    /// The kernel refuses a lowered match anywhere but at a face, an overlap or 13.7's check.
    KernelRefused {
        /// The rule that was at work. The implementation does not know it, and leaves `None`;
        /// [`crate::stop::finish`] fills it in.
        asked: Option<Asked>,
        /// Δ there, as far as whoever made the fault had it.
        state: Vec<WhyEntry<T>>,
        /// The kernel's refusal, whole.
        refusal: T::Kernel,
    },
    /// An invariant of 3.9 fails (debug builds).
    StateBroken {
        /// Which.
        invariant: Invariant,
        /// Δ.
        state: Vec<WhyEntry<T>>,
    },
    /// "Lives before" said yes and the walk found nothing (17.2).
    NoWitness {
        /// a with T; a type stands as its own type.
        value: Typed<T::V>,
        /// w.
        before: T::Var,
        /// The client.
        client: Client,
        /// The part `v : D` at which the walk ended; a type, a dimension or a cofibration stands as its own
        /// type.
        part: Typed<T::V>,
        /// The entry of C that heads it; none where the walk ended at a form that it does not enter.
        headed_by: Option<T::Var>,
    },
    /// W1 fails on what the walk wrote (every build).
    WitnessNames {
        /// The witness.
        witness: Typed<T::V>,
        /// What it names.
        names: T::Var,
    },
    /// W2 fails (debug builds): a' and a at T.
    WitnessDiffers(Differs<T>),
    /// A debug build's type check of a value handed to a judgment fails (19.9, 2).
    IllTypedToAJudgment {
        /// The value.
        value: Typed<T::V>,
        /// The rule that was asking; filled in like [`Fault::KernelRefused`]'s.
        asked: Option<Asked>,
    },
    /// A derived definition that the declaration's shape promises is not there, and was not refused
    /// (18.6).
    DerivedLacks {
        /// The declaration.
        family: T::Sort,
        /// What was wanted.
        wanted: Derived<T>,
    },
    /// The statement's walk and the tree disagree on whether a case is refuted (13.5).
    WalkAndTreeDiffer {
        /// The clause.
        clause: ClauseAt<T>,
        /// The label at the case.
        case: Box<Label<T>>,
        /// What the tree says.
        tree_refutes: bool,
    },
    /// A conversion at the leaf fails, or one name has two values (13.8, 1 and 2).
    LeafDiffers {
        /// The two.
        differs: Differs<T>,
        /// The name, in the second case.
        name: Option<PatVar>,
    },
    /// [`Sem::first_stop`] was asked when nothing had stopped (19.7).
    NothingStopped,
}

impl<T: Types> Fault<T> {
    /// The fault with the rule that was asking, where it has a place for one that is still empty.
    pub fn asked_by(self, by: Asked) -> Fault<T> {
        match self {
            Fault::KernelRefused {
                asked: None,
                state,
                refusal,
            } => Fault::KernelRefused {
                asked: Some(by),
                state,
                refusal,
            },
            Fault::IllTypedToAJudgment { value, asked: None } => Fault::IllTypedToAJudgment {
                value,
                asked: Some(by),
            },
            other => other,
        }
    }
}
