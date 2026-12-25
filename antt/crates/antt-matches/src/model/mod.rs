// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! A small model of [`Sem`], with no kernel: so that every module of this crate can be tested alone.
//!
//! **What it has.** Typed terms over variables of Γ ([`Model::outer`]) and of Δ ([`Sem::fresh`]); data
//! types with parameters and indices from a table that is easy to add to ([`Model::declare_data`];
//! [`prelude`] has ℕ, Bool, ⊥, Vec, Fin, Le and Id); record types with η, the unit type ⊤ among them;
//! Π types with η, λ and neutral applications (`g a`); J and J', which compute at `refl`, and
//! eliminators, which compute at a constructor; universes,
//! and one pretype; metavariables that block. Conversion is type-directed, on normal forms. Values
//! can be put for OUTER variables ([`Model::instance`]), so that a test can hold a derivation at an
//! open text against one at an instance (Law 2). Stops are sticky (19.7); a limit is a count of
//! steps ([`Model::fuel`]). A term ([`Term`]) is a plain tree, which the model's own tests can print.
//!
//! The derived definitions (`no_confusion`, `ap_c`, `Below`, `rec_below`) compute by 9.6's equations
//! ([`Prim`]), so a test can ask of an emitted term that each clause holds by `refl`.
//!
//! **Dimensions** ([`cube`]): 𝕀 with 0, 1 and variables; faces, 𝔽 and `[φ]`; a context restricted to a face;
//! extension types, with their boundary met at a neutral too; path constructors, which compute to a
//! declared face's value where the face holds, and the eliminator at them (14.2). **Of the Kan operations `coe` alone**, which
//! computes at one dimension twice, at a constructor of a data type with no index, and at a constant line of one with no parameter
//! either; no `hcom`, no `V`; a declared face whose value is none of a constructor applied or a recursive
//! field is opaque, and of the kind Composite, at which section 14 only ever refuses. **Cubical subtypes**
//! `A [ φ ↦ u ]`, with what goes in and comes out, which the surface text does not write.
//!
//! **What it has not:** a type checker ([`Sem::debug_check`] is as provided). A stuck
//! `no_confusion` at one constructor on both sides has no type that the model knows, so what it is
//! applied to is compared with no η.
//!
//! **How a value is held.** A [`Val`] is a position in the model's arena of nodes, each in normal form.
//! A binder's variable has a number of its own, used once; a binder is only ever opened at a fresh
//! variable or at an argument, so substitution needs no renaming.

use std::cell::Cell;
use std::rc::Rc;

use crate::judge::Key;
use crate::sem::Bound;
use crate::sem::{
    Ask, Check, Client, ClosedBy, ConDecl, ConTele, Copied, Declared, Derived, Dom, ElimHead,
    ExtAt, FaceKind, FieldDecl, FieldSet, Hint, JForm, Leaf, Neutral, Open, Place, Question,
    Reading, Recursive, Rho, SegEntry, Segment, Sem, Silent, SortOf, Subject, Tele, TeleOf,
    TypeHead, Typed, Types, ValueHead, Waited,
};
use crate::state::{Label, Nodes};
use crate::stop::{Stop, Stopped};
use crate::text::{ClauseId, Form, FunctionId};
use crate::why::{Failed, Fault};

pub mod cube;
#[cfg(test)]
mod fixtures;
pub mod prelude;
pub mod print;
pub mod read;
#[cfg(test)]
mod tests;

pub use cube::Face;

/// The model's family of types: a marker.
pub struct M;

/// A value: a position in the arena.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Val(u32);
/// A variable, of any zone. (The order is that in which they were made.)
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct VarId(u32);
/// A declared data type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SortId(u32);
/// A declared constructor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ConId(u32);
/// A declared record type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RecId(u32);
/// A field of a declared record type, by its position.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FieldId {
    /// The record.
    pub rec: RecId,
    /// The position.
    pub index: usize,
}
/// The record of a [`FieldId`] of a record type that has no declaration (what `Below` computes to).
pub const NO_DECLARATION: RecId = RecId(u32::MAX);
/// A metavariable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MetaId(pub u32);
/// A span of text: a number that a test chooses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span(pub u32);
/// A value under one binder.
#[derive(Clone, Copy, Debug)]
pub struct Clo {
    var: VarId,
    body: Val,
}
/// The model's one limit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Steps;

impl Types for M {
    type V = Val;
    type Cof = Face;
    type Sort = SortId;
    type Con = ConId;
    type Record = RecId;
    type Field = FieldId;
    type Meta = MetaId;
    type At = Span;
    type Clo = Clo;
    type Lv = u8;
    type Tm = Rc<Term>;
    type Var = VarId;
    type Limit = Steps;
    type Kernel = ();
}

/// A node of the arena: a normal form.
#[derive(Clone, Debug)]
enum Node {
    Var(VarId),
    /// A neutral application.
    App(Val, Val),
    Lam(VarId, Val),
    Pi {
        dom: Val,
        var: VarId,
        cod: Val,
    },
    Data(SortId, Vec<Val>, Vec<Val>),
    /// The parameters are not kept: a constructor's value is read at its type.
    Con(ConId, Vec<Val>),
    Record(RecId, Vec<Val>),
    Tuple(Vec<Val>),
    /// A neutral projection.
    Proj(Val, usize),
    Universe(u8),
    /// `Unit {ℓ}`: the record type with no field, at a level (9.5's padding; what `Below` computes to at
    /// a constructor with no recursive field, which must keep `Below`'s own universe: 3.3).
    Unit(u8),
    Pretype,
    /// 𝕀.
    Interval,
    /// 0 (`false`) or 1 (`true`).
    Dim(bool),
    /// 𝔽.
    Cofibrations,
    /// A cofibration as a value: what is put for a cofibration variable.
    Cof(Face),
    /// `[φ]`.
    Proofs(Face),
    /// `*`, the proof.
    Proof,
    /// `(ī : 𝕀) → A [ φₖ ↦ uₖ ]`: the family and each face with its value stand over the dimensions.
    Ext {
        dims: Vec<VarId>,
        family: Val,
        faces: Vec<(Face, Val)>,
    },
    /// `⟨ī⟩ t`.
    ExtLam(Vec<VarId>, Val),
    /// A neutral `e @ r̄`: no face of e's type holds at r̄.
    ExtApp(Val, Vec<Val>),
    /// A neutral `coe r s (i. A) t`.
    Coe(Rc<CoeNode>),
    /// A cubical subtype `A [ φₖ ↦ uₖ ]`: a pretype.
    Sub {
        ty: Val,
        faces: Vec<(Face, Val)>,
    },
    /// An element of a subtype, made of one of A. (The surface text writes neither this nor the next.)
    InS(Val),
    /// A neutral element of a subtype, taken as one of A: no face of its type holds.
    OutS(Val),
    Meta(MetaId),
    /// A J or a J' that is stuck on its equation.
    J {
        solved: JForm,
        ty: Val,
        a: Val,
        motive: Val,
        base: Val,
        b: Val,
        q: Val,
    },
    /// An eliminator that is stuck on its scrutinee.
    Elim(Rc<ElimNode>),
    /// A derived definition (9.6) with the arguments that it has so far: fewer than it takes, or all
    /// of them and stuck.
    Prim(Prim, SortId, Vec<Val>),
    /// A record type with no declaration: a × type, `(x : A) × B x`, of any number of fields, each
    /// with its binder and its type over the earlier binders. It is also what `Below` computes to
    /// (9.6), and 7.2's L. It has η, as every record type has.
    Sigma(Vec<(VarId, Val)>),
    /// What the model does not compute: a derived definition, a body that no test gave, by its print.
    Opaque(Rc<str>),
}

/// A derived definition of a data type (9.6), as the model computes it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prim {
    /// `Y.no_confusion {κ} ps R s t e`; at `(c ā , c ā , refl)` it is `λ k. k refl̄ refl`. (The level
    /// is kept for the print alone; the model's data types have no level parameter.)
    NoConfusion(u8),
    /// `Y.ap_c ps ā b̄ q̄`; at `refl̄` it is `refl`.
    Ap(ConId),
    /// `Y.Below ps P ȳ y`; at `c z̄` it is the record type that lists, for each recursive field z in
    /// order, `P z` and `Y.Below ps P z`.
    Below(u8),
    /// `Y.rec_below ps P F ȳ y`, which is `F ȳ y (Y.below ps P F ȳ y)`.
    RecBelow(u8),
    /// `Y.below ps P F ȳ y`; at `c z̄` it is the record that lists, for each recursive field z in
    /// order, `Y.rec_below ps P F z` and `Y.below ps P F z`. No rule emits it.
    BelowValue(u8),
}

/// The parts of a stuck eliminator: `elim_X ps P m̄ ē x`.
#[derive(Clone, Debug)]
struct ElimNode {
    sort: SortId,
    ps: Vec<Val>,
    motive: Val,
    /// At a `mutual` signature: the motives of the other sorts that have one ([`ElimHead::siblings`]),
    /// in the signature's order. A sort that is neither X nor listed has `λ ȳ y'. Unit {level}`.
    siblings: Vec<(SortId, Val)>,
    /// κ: read for that padding alone.
    level: u8,
    /// The methods of X's and the listed sorts' constructors, in the signature's declared order.
    methods: Vec<Val>,
    indices: Vec<Val>,
    scrutinee: Val,
}

/// The parts of a `coe` that does not compute.
#[derive(Clone, Debug)]
struct CoeNode {
    from: Val,
    to: Val,
    /// Bound in the line.
    dim: VarId,
    line: Val,
    of: Val,
}

/// Where a variable comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Zone {
    /// Of Γ.
    Outer,
    /// Made by `fresh` or `copy`: of Δ, as far as the model knows.
    Ours,
    /// A binder's own, a declaration's generic variable, or a variable that a judgment made for
    /// itself.
    Bound,
}

struct VarInfo {
    name: String,
    ty: Val,
    zone: Zone,
}

struct DataDecl {
    name: String,
    level: u8,
    params: Vec<VarId>,
    indices: Vec<VarId>,
    cons: Vec<ConId>,
    below: Open,
    /// The sorts of its signature, itself among them.
    signature: Vec<SortId>,
}

struct ConInfo {
    name: String,
    sort: SortId,
    fields: Vec<VarId>,
    implicit: Vec<bool>,
    target: Vec<Val>,
    /// A path constructor's dimensions, bound after its fields; none at a point constructor.
    dims: Vec<VarId>,
    /// Its declared faces, each with its value, over the fields and the dimensions, and its kind (14.1).
    faces: Vec<(Face, Val, FaceKind<M>)>,
}

struct RecDecl {
    name: String,
    level: u8,
    params: Vec<VarId>,
    fields: Vec<VarId>,
}

/// What stopped the match first.
#[derive(Clone, Copy)]
enum Halt {
    Limit,
    Waits(MetaId),
    NoWitness(Typed<Val>, VarId, Client),
    /// Something outside the match refused: a body, or a call in one.
    Outside,
}

/// How a test gives a clause its body: from the leaf, a term.
pub type BodyOf = Rc<dyn Fn(&mut Model, &Leaf<M>) -> Ask<Rc<Term>>>;

/// The model.
pub struct Model {
    arena: Vec<Node>,
    vars: Vec<VarInfo>,
    /// The variables of zone `Ours` that are in scope, in the order in which they were made.
    alive: Vec<VarId>,
    data: Vec<DataDecl>,
    cons: Vec<ConInfo>,
    records: Vec<RecDecl>,
    /// The faces that have been made ([`cube`]).
    faces: Vec<cube::Disjuncts>,
    /// The faces that are assumed, as one substitution ([`Sem::assume`]); it ends with the scope.
    restricted: Vec<(VarId, Val)>,
    halted: Option<Halt>,
    /// How many steps of evaluation and conversion are left before the limit is met.
    pub fuel: u64,
    /// How often [`Sem::probe_stack`] was asked.
    pub probes: u32,
    /// Whether a hole is written in the declaration's text (16.6 (b)): then a face check that waits is
    /// forgotten and counted ([`Sem::a_face_check_waits`]).
    pub sketch: bool,
    /// The face checks that are owed so.
    pub owed_face_checks: u32,
    /// How often a term was stood for because a face check on which its type rests is owed
    /// ([`Sem::stands_for_what_is_owed`]). The model hands the term itself back: it has no metavariable to solve later.
    pub stood_for: u32,
    /// Whether [`Model::show`] writes each variable's number after its name: two variables of one name
    /// can then be told apart.
    pub numbered: bool,
    /// What [`Sem::seeking`] answers.
    pub second_run: bool,
    /// Whether [`Sem::seeking`] has answered `false`: the note without which there is no second run
    /// (19.4).
    pub unsought: Cell<bool>,
    /// The binders of the matches whose bodies are being read, outermost first.
    shelved: Vec<Vec<VarId>>,
    /// The word that stands at each span that [`Model::span`] made: a binder is named after it.
    words: Vec<String>,
    /// Why a body was refused outside the match, if one was ([`Stopped::refused_outside`]).
    pub said_outside: Option<String>,
    /// The refusal of a call in a body, if one was refused.
    pub refused_call: Option<Failed<M, ()>>,
    /// The clauses' bodies; a clause with none gets [`Term::Body`].
    pub bodies: Vec<(ClauseId, BodyOf)>,
    /// What [`Sem::states_clauses`] answers: whether each clause is stated (section 13).
    pub states: bool,
    /// The functions that are being defined, each as 13.6's opaque variable: a variable of Γ at the declared
    /// type, by the function's place in its block ([`Sem::the_function`]). A test that sets `states` fills it.
    pub opaque: Vec<(VarId, Val)>,
    /// Whether a body is being read by [`Sem::read_opaque`]: a call in it is then that variable applied.
    pub reading_opaque: bool,
    /// The questions that [`Sem::to_confirm`] was handed, in order: the clause; `Π Λ. Id …`, closed over all of Λ; how many
    /// binders Λ has; and which check asks.
    pub questions: Vec<(ClauseId, Rc<Term>, usize, Check)>,
    /// What [`Sem::tests_leaves`] answers: whether 20.7's test is made at each leaf.
    pub tests_leaves: bool,
    /// What [`Sem::silent`] was told, in order: the check, the clause, and the name of what was met (`TooLong` where Λ was).
    pub silent: Vec<(Check, ClauseId, String)>,
}

/// An emitted term: a plain tree.
#[derive(Debug)]
pub enum Term {
    /// A variable.
    Var(VarId),
    /// `λ x. t`.
    Lam(VarId, Rc<Term>),
    /// `(x : A) → B`.
    Pi(VarId, Rc<Term>, Rc<Term>),
    /// An application.
    App(Rc<Term>, Vec<Rc<Term>>),
    /// `elim_X ps P m̄ ē x`.
    Elim {
        /// X.
        sort: SortId,
        /// ps.
        ps: Vec<Rc<Term>>,
        /// P.
        motive: Rc<Term>,
        /// The other sorts' motives, at a `mutual` signature.
        siblings: Vec<(SortId, Rc<Term>)>,
        /// κ.
        level: u8,
        /// m̄.
        methods: Vec<Rc<Term>>,
        /// ē.
        indices: Vec<Rc<Term>>,
        /// x.
        scrutinee: Rc<Term>,
    },
    /// J or J', with its six arguments: T, a, the motive, the base, b, q.
    J(JForm, [Rc<Term>; 6]),
    /// `refl`.
    Refl,
    /// A data type applied: only a read-back makes one.
    Data(SortId, Vec<Rc<Term>>),
    /// A record type applied: only a read-back makes one.
    Record(RecId, Vec<Rc<Term>>),
    /// A constructor applied to its fields.
    Con(ConId, Vec<Rc<Term>>),
    /// `t.k`.
    Proj(Rc<Term>, usize),
    /// A record's value.
    Tuple(Vec<Rc<Term>>),
    /// `the A t`.
    Ascribe(Rc<Term>, Rc<Term>),
    /// `Type ℓ`.
    Universe(u8),
    /// `Unit {ℓ}`.
    Unit(u8),
    /// The pretype.
    Pretype,
    /// 𝕀.
    Interval,
    /// 0 or 1.
    Dim(bool),
    /// 𝔽.
    Cofibrations,
    /// A cofibration.
    Cof(Face),
    /// `[φ]`.
    Proofs(Face),
    /// `*`.
    Proof,
    /// `(ī : 𝕀) → A [ φₖ ↦ uₖ ]`.
    Ext(Vec<VarId>, Rc<Term>, Vec<(Face, Rc<Term>)>),
    /// `⟨ī⟩ t`.
    ExtLam(Vec<VarId>, Rc<Term>),
    /// `e @ r̄`.
    ExtApp(Rc<Term>, Vec<Rc<Term>>),
    /// `coe r s (i. A) t`: r, s, i, A, t.
    Coe(Rc<Term>, Rc<Term>, VarId, Rc<Term>, Rc<Term>),
    /// `A [ φₖ ↦ uₖ ]`.
    Sub(Rc<Term>, Vec<(Face, Rc<Term>)>),
    /// Into a subtype.
    InS(Rc<Term>),
    /// Out of one.
    OutS(Rc<Term>),
    /// A metavariable.
    Meta(MetaId),
    /// A derived definition (9.6).
    Derived(SortId, Prim),
    /// A record type with no declaration: only a read-back makes one.
    Sigma(Vec<(VarId, Rc<Term>)>),
    /// Something by its name alone: what was opaque.
    Named(Rc<str>),
    /// The body of a clause that the test gave no body.
    Body(ClauseId),
}

// ---------------------------------------------------------------------------------------------
// Building: variables, declarations, values
// ---------------------------------------------------------------------------------------------

impl Model {
    /// An empty model: no declaration, no variable. [`prelude::Prelude::new`] gives one with a table.
    pub fn new() -> Model {
        Model {
            arena: Vec::new(),
            vars: Vec::new(),
            alive: Vec::new(),
            data: Vec::new(),
            cons: Vec::new(),
            records: Vec::new(),
            faces: Vec::new(),
            restricted: Vec::new(),
            halted: None,
            // (a stated clause costs steps of its own: see `states` below)
            fuel: match std::env::var_os("ANTT_MODEL_STATES") {
                Some(_) => 50_000_000,
                None => 1_000_000,
            },
            probes: 0,
            sketch: false,
            owed_face_checks: 0,
            stood_for: 0,
            numbered: false,
            second_run: false,
            unsought: Cell::new(false),
            shelved: Vec::new(),
            words: Vec::new(),
            said_outside: None,
            refused_call: None,
            bodies: Vec::new(),
            // (`ANTT_MODEL_STATES=1 cargo test` runs every test of the crate with each clause stated.)
            states: std::env::var_os("ANTT_MODEL_STATES").is_some(),
            opaque: Vec::new(),
            reading_opaque: false,
            questions: Vec::new(),
            tests_leaves: std::env::var_os("ANTT_MODEL_STATES").is_some(),
            silent: Vec::new(),
        }
    }

    fn node(&self, v: Val) -> &Node {
        &self.arena[v.0 as usize]
    }

    fn put(&mut self, node: Node) -> Val {
        self.arena.push(node);
        Val((self.arena.len() - 1) as u32)
    }

    fn new_var(&mut self, name: &str, ty: Val, zone: Zone) -> VarId {
        self.vars.push(VarInfo {
            name: name.to_owned(),
            ty,
            zone,
        });
        VarId((self.vars.len() - 1) as u32)
    }

    /// The variables that a term names which are the crate's own binders, and which no λ, Π or × ABOVE the
    /// occurrence binds, each once, in the order in which they are met; an ascription's type is looked
    /// into too. **An emitted definition has none:** the model evaluates a term that names a binder
    /// whose scope has ended without a murmur, and the real judge refuses it ("names the variable at
    /// level 3, which nothing above it binds").
    pub fn unbound(&self, t: &Term) -> Vec<VarId> {
        fn all(m: &Model, ts: &[Rc<Term>], bound: &mut Vec<VarId>, out: &mut Vec<VarId>) {
            for t in ts {
                go(m, t, bound, out);
            }
        }
        fn names(m: &Model, face: Face, bound: &mut Vec<VarId>, out: &mut Vec<VarId>) {
            for x in m.face_names(face) {
                go(m, &Term::Var(x), bound, out);
            }
        }
        fn go(m: &Model, t: &Term, bound: &mut Vec<VarId>, out: &mut Vec<VarId>) {
            match t {
                Term::Var(x) => {
                    let ours = m.vars[x.0 as usize].zone == Zone::Ours;
                    if ours && !bound.contains(x) && !out.contains(x) {
                        out.push(*x);
                    }
                }
                Term::Lam(x, body) => {
                    bound.push(*x);
                    go(m, body, bound, out);
                    bound.pop();
                }
                Term::Pi(x, dom, cod) => {
                    go(m, dom, bound, out);
                    bound.push(*x);
                    go(m, cod, bound, out);
                    bound.pop();
                }
                Term::Sigma(fields) => {
                    for (x, ty) in fields {
                        go(m, ty, bound, out);
                        bound.push(*x);
                    }
                    bound.truncate(bound.len() - fields.len());
                }
                Term::App(f, args) => {
                    go(m, f, bound, out);
                    all(m, args, bound, out);
                }
                Term::Elim {
                    ps,
                    motive,
                    siblings,
                    methods,
                    indices,
                    scrutinee,
                    ..
                } => {
                    all(m, ps, bound, out);
                    go(m, motive, bound, out);
                    for (_, p) in siblings {
                        go(m, p, bound, out);
                    }
                    all(m, methods, bound, out);
                    all(m, indices, bound, out);
                    go(m, scrutinee, bound, out);
                }
                Term::J(_, parts) => all(m, parts, bound, out),
                Term::Data(_, ts) | Term::Record(_, ts) | Term::Con(_, ts) | Term::Tuple(ts) => {
                    all(m, ts, bound, out);
                }
                Term::Proj(p, _) => go(m, p, bound, out),
                Term::Ascribe(ty, t) => {
                    go(m, ty, bound, out);
                    go(m, t, bound, out);
                }
                Term::Cof(face) | Term::Proofs(face) => names(m, *face, bound, out),
                Term::Ext(dims, family, faces) => {
                    bound.extend(dims);
                    go(m, family, bound, out);
                    for (face, value) in faces {
                        names(m, *face, bound, out);
                        go(m, value, bound, out);
                    }
                    bound.truncate(bound.len() - dims.len());
                }
                Term::ExtLam(dims, body) => {
                    bound.extend(dims);
                    go(m, body, bound, out);
                    bound.truncate(bound.len() - dims.len());
                }
                Term::ExtApp(e, dims) => {
                    go(m, e, bound, out);
                    all(m, dims, bound, out);
                }
                Term::Coe(r, s, i, line, t) => {
                    all(m, &[r.clone(), s.clone(), t.clone()], bound, out);
                    bound.push(*i);
                    go(m, line, bound, out);
                    bound.pop();
                }
                Term::Sub(ty, faces) => {
                    go(m, ty, bound, out);
                    for (face, value) in faces {
                        names(m, *face, bound, out);
                        go(m, value, bound, out);
                    }
                }
                Term::InS(t) | Term::OutS(t) => go(m, t, bound, out),
                Term::Interval | Term::Dim(_) | Term::Cofibrations | Term::Proof => {}
                Term::Refl
                | Term::Universe(_)
                | Term::Unit(_)
                | Term::Pretype
                | Term::Meta(_)
                | Term::Derived(..)
                | Term::Named(_)
                | Term::Body(_) => {}
            }
        }
        let mut out = Vec::new();
        go(self, t, &mut Vec::new(), &mut out);
        out
    }

    /// A new span of text, at which this word stands.
    pub fn span(&mut self, word: &str) -> Span {
        self.words.push(word.to_owned());
        Span((self.words.len() - 1) as u32)
    }

    /// Stops the match because something outside it refused (a body that does not check).
    pub fn refuse_outside<R>(&mut self, why: String) -> Ask<R> {
        self.said_outside.get_or_insert(why);
        self.halt(Halt::Outside)
    }

    /// A variable as a value.
    pub fn var_value(&mut self, x: VarId) -> Val {
        self.put(Node::Var(x))
    }

    /// A variable of Γ.
    pub fn outer(&mut self, name: &str, ty: Val) -> (VarId, Val) {
        let x = self.new_var(name, ty, Zone::Outer);
        (x, self.var_value(x))
    }

    /// A generic variable, for a declaration's parameter, index or field, or for a binder.
    pub fn generic(&mut self, name: &str, ty: Val) -> (VarId, Val) {
        let x = self.new_var(name, ty, Zone::Bound);
        (x, self.var_value(x))
    }

    /// A metavariable, as a type or as a value: every judgment that must look at it waits.
    pub fn meta(&mut self, m: MetaId) -> Val {
        self.put(Node::Meta(m))
    }

    /// `Type ℓ`.
    pub fn universe_value(&mut self, level: u8) -> Val {
        self.put(Node::Universe(level))
    }

    /// The one pretype.
    pub fn pretype(&mut self) -> Val {
        self.put(Node::Pretype)
    }

    /// 𝕀.
    pub fn interval(&mut self) -> Val {
        self.put(Node::Interval)
    }

    /// 0 or 1.
    pub fn end(&mut self, one: bool) -> Val {
        self.put(Node::Dim(one))
    }

    /// 𝔽.
    pub fn cofibrations(&mut self) -> Val {
        self.put(Node::Cofibrations)
    }

    /// A cofibration as a value: to be put for a cofibration variable ([`Model::instance`]).
    pub fn face_value(&mut self, face: Face) -> Val {
        self.put(Node::Cof(face))
    }

    /// `[φ]`.
    pub fn proofs(&mut self, face: Face) -> Val {
        self.put(Node::Proofs(face))
    }

    /// `(ī : 𝕀) → family [ face ↦ value … ]`, ī generic variables at 𝕀 over which the rest stands.
    pub fn ext_value(&mut self, dims: Vec<VarId>, family: Val, faces: Vec<(Face, Val)>) -> Val {
        self.put(Node::Ext {
            dims,
            family,
            faces,
        })
    }

    /// `⟨ī⟩ body`.
    pub fn ext_lam_value(&mut self, dims: Vec<VarId>, body: Val) -> Val {
        self.put(Node::ExtLam(dims, body))
    }

    /// `ty [ face ↦ value … ]`.
    pub fn sub_value(&mut self, ty: Val, faces: Vec<(Face, Val)>) -> Val {
        self.put(Node::Sub { ty, faces })
    }

    /// A variable's name as a print has it.
    fn shown_name(&self, x: VarId) -> String {
        let name = &self.vars[x.0 as usize].name;
        if self.numbered {
            format!("{name}#{}", x.0)
        } else {
            name.clone()
        }
    }

    /// `(x : dom) → cod`, x a generic variable over which `cod` stands.
    pub fn pi_value(&mut self, x: VarId, cod: Val) -> Val {
        let dom = self.vars[x.0 as usize].ty;
        self.put(Node::Pi { dom, var: x, cod })
    }

    /// `dom → cod`.
    pub fn arrow(&mut self, dom: Val, cod: Val) -> Val {
        let (x, _) = self.generic("_", dom);
        self.pi_value(x, cod)
    }

    /// `λ x. body`, x a generic variable over which `body` stands.
    pub fn lam_value(&mut self, x: VarId, body: Val) -> Val {
        self.put(Node::Lam(x, body))
    }

    /// Declares a data type: its parameters and its index variables are generic variables, each
    /// typed over the earlier ones. Its constructors follow by [`Model::declare_con`].
    pub fn declare_data(
        &mut self,
        name: &str,
        level: u8,
        params: Vec<VarId>,
        indices: Vec<VarId>,
    ) -> SortId {
        self.data.push(DataDecl {
            name: name.to_owned(),
            level,
            params,
            indices,
            cons: Vec::new(),
            below: Open::Open,
            signature: vec![SortId(self.data.len() as u32)],
        });
        SortId((self.data.len() - 1) as u32)
    }

    /// Says of data types that are declared, and have no constructor yet, that they are one `mutual`
    /// signature, in this order. They share their parameters.
    pub fn declare_together(&mut self, sorts: &[SortId]) {
        for s in sorts {
            let decl = &mut self.data[s.0 as usize];
            assert!(
                decl.cons.is_empty(),
                "a signature is declared before its constructors"
            );
            decl.signature = sorts.to_vec();
        }
    }

    /// Says of a declared data type that its shape has no `Below` (18.6, D2), for a test of `NoBelow`
    /// and of 11.3's second passing-over: the model has neither path constructors nor `mutual`.
    pub fn close_below(&mut self, sort: SortId, by: ClosedBy) {
        self.data[sort.0 as usize].below = Open::ClosedByShape(by);
    }

    /// Declares a constructor: its fields are generic variables (with whether each is implicit),
    /// typed over the type's parameters and the earlier fields; `target` is its target's indices,
    /// over the same.
    pub fn declare_con(
        &mut self,
        sort: SortId,
        name: &str,
        fields: Vec<(VarId, bool)>,
        target: Vec<Val>,
    ) -> ConId {
        let (fields, implicit) = fields.into_iter().unzip();
        self.cons.push(ConInfo {
            name: name.to_owned(),
            sort,
            fields,
            implicit,
            target,
            dims: Vec::new(),
            faces: Vec::new(),
        });
        let con = ConId((self.cons.len() - 1) as u32);
        self.data[sort.0 as usize].cons.push(con);
        con
    }

    /// Makes the constructor that was declared last a PATH constructor: `dims` are generic variables at 𝕀,
    /// bound after its fields; each face, with its value, stands over the fields and the dimensions. A
    /// face's kind is read off its value (14.1): an earlier constructor applied is a neighbor's; a
    /// recursive field, bare or applied, a hypothesis's; anything else is told as a composite. Such a shape
    /// has neither `no_confusion` nor `Below` (18.6, D2).
    pub fn declare_faces(&mut self, con: ConId, dims: Vec<VarId>, faces: Vec<(Face, Val)>) {
        let (sort, fields) = {
            let info = &self.cons[con.0 as usize];
            (info.sort, info.fields.clone())
        };
        let faces = (faces.into_iter())
            .map(|(face, value)| {
                let mut head = value;
                while let Node::App(f, _) = self.node(head) {
                    head = *f;
                }
                let kind = match self.node(head) {
                    Node::Con(d, _) if head == value => FaceKind::Neighbor(*d),
                    Node::Var(z)
                        if fields.contains(z) && self.ends_in(self.vars[z.0 as usize].ty, sort) =>
                    {
                        FaceKind::Hypothesis
                    }
                    _ => FaceKind::Composite,
                };
                (face, value, kind)
            })
            .collect();
        let info = &mut self.cons[con.0 as usize];
        (info.dims, info.faces) = (dims, faces);
        self.data[sort.0 as usize].below = Open::ClosedByShape(ClosedBy::PathConstructor);
    }

    /// Declares a record type, with η: its fields are generic variables, typed over its parameters
    /// and the earlier fields.
    pub fn declare_record(
        &mut self,
        name: &str,
        level: u8,
        params: Vec<VarId>,
        fields: Vec<VarId>,
    ) -> RecId {
        self.records.push(RecDecl {
            name: name.to_owned(),
            level,
            params,
            fields,
        });
        RecId((self.records.len() - 1) as u32)
    }

    /// The × type of these types, none of which depends on another.
    pub fn sigma_value(&mut self, types: Vec<Val>) -> Val {
        let fields = types
            .into_iter()
            .map(|ty| (self.generic("_", ty).0, ty))
            .collect();
        self.put(Node::Sigma(fields))
    }

    /// A data type at parameters and indices.
    pub fn data_value(&mut self, sort: SortId, ps: Vec<Val>, indices: Vec<Val>) -> Val {
        self.put(Node::Data(sort, ps, indices))
    }

    /// A record type at parameters.
    pub fn record_value(&mut self, rec: RecId, ps: Vec<Val>) -> Val {
        self.put(Node::Record(rec, ps))
    }

    /// A constructor at fields; a path constructor at its fields and then its dimensions.
    pub fn con_value(&mut self, con: ConId, fields: Vec<Val>) -> Val {
        // (after a stop nothing that is built is used)
        match self.con_at(con, fields.clone()) {
            Ok(value) => value,
            Err(_) => self.put(Node::Con(con, fields)),
        }
    }

    /// A record's value.
    pub fn tuple_value(&mut self, fields: Vec<Val>) -> Val {
        self.put(Node::Tuple(fields))
    }

    /// The field of a record type at a position.
    pub fn field(&self, rec: RecId, index: usize) -> FieldId {
        FieldId { rec, index }
    }

    /// A value at an instance of OUTER variables: σ on Γ (Law 2). **A variable of Γ whose own TYPE names what σ
    /// replaces keeps the type that it was declared at:** σ is to put a fresh variable, at the type's instance, for
    /// it too. (It matters at a cubical subtype alone, whose element is its boundary's value where a face holds.)
    pub fn instance(&mut self, v: Val, sigma: &[(VarId, Val)]) -> Ask<Val> {
        debug_assert!(
            sigma
                .iter()
                .all(|(x, _)| self.vars[x.0 as usize].zone == Zone::Outer)
        );
        self.subst(v, sigma)
    }
}

// ---------------------------------------------------------------------------------------------
// Stops
// ---------------------------------------------------------------------------------------------

impl Model {
    fn halt<R>(&mut self, halt: Halt) -> Ask<R> {
        self.halted.get_or_insert(halt);
        Err(Stop::made_by_the_implementation())
    }

    /// Runs `f` as on an instance of its own (19.7, 19.8): with no stop behind it, and, inside a body,
    /// with the match's own binders as Δ again. That is how a test's body calls
    /// [`crate::rec::serve`]. It says besides whether `f` waited, and on what; a wait there is forgotten
    /// afterward, as the elaborator's second instance is dropped, and any other stop stays.
    pub fn aside<R>(&mut self, f: impl FnOnce(&mut Model) -> R) -> (R, Option<MetaId>) {
        let before = self.halted.take();
        let inner = self
            .shelved
            .last()
            .cloned()
            .map(|ours| std::mem::replace(&mut self.alive, ours));
        let r = f(self);
        if let Some(inner) = inner {
            self.alive = inner;
        }
        let waited = match self.halted {
            Some(Halt::Waits(m)) => Some(m),
            _ => None,
        };
        if before.is_some() || waited.is_some() {
            self.halted = before;
        }
        (r, waited)
    }

    /// **Every level that is handed to a builder is held to the type that it is the level of** (9.5:
    /// "every level is read from the types in hand; none is guessed"): the surface text and the
    /// model's values drop levels, so without this no test could see a wrong one. A wrong level is a
    /// panic. The check costs the match no step, and is passed over once the match has stopped or
    /// where the type is a pretype.
    fn hold_the_level(&mut self, what: &str, level: u8, ty: impl FnOnce(&mut Model) -> Ask<Val>) {
        if self.halted.is_some() {
            return;
        }
        let fuel = std::mem::replace(&mut self.fuel, 1_000_000);
        if let Ok(ty) = ty(self)
            && let Ok(SortOf::Kan(found)) = self.sort(ty)
        {
            assert_eq!(
                found,
                level,
                "the level of {what}, which is {}",
                self.show(ty)
            );
        }
        self.fuel = fuel;
        self.halted = None;
    }

    /// Every operation that answers through `Ask` begins here: after the first stop it stops again
    /// (19.7), and a step is counted.
    fn tick(&mut self) -> Ask<()> {
        if self.halted.is_some() {
            return Err(Stop::made_by_the_implementation());
        }
        if self.fuel == 0 {
            return self.halt(Halt::Limit);
        }
        self.fuel -= 1;
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Evaluation: substitution that keeps normal forms
// ---------------------------------------------------------------------------------------------

impl Model {
    fn subst_all(&mut self, vs: &[Val], map: &[(VarId, Val)]) -> Ask<Vec<Val>> {
        vs.iter().map(|v| self.subst(*v, map)).collect()
    }

    fn subst_beneath(&mut self, binder: VarId, v: Val, map: &[(VarId, Val)]) -> Ask<Val> {
        if map.iter().any(|(x, _)| *x == binder) {
            let rest: Vec<(VarId, Val)> =
                map.iter().filter(|(x, _)| *x != binder).copied().collect();
            return self.subst(v, &rest);
        }
        self.subst(v, map)
    }

    fn subst(&mut self, v: Val, map: &[(VarId, Val)]) -> Ask<Val> {
        self.tick()?;
        Ok(match self.node(v).clone() {
            Node::Var(x) => map.iter().find(|(y, _)| *y == x).map_or(v, |(_, to)| *to),
            Node::App(f, a) => {
                let (f, a) = (self.subst(f, map)?, self.subst(a, map)?);
                self.app_value(f, a)?
            }
            // (A binder's own variable can stand in the map: `lam` abstracts a variable of Δ. Beneath
            // the binder it is bound, and is not replaced.)
            Node::Lam(x, body) => {
                let body = self.subst_beneath(x, body, map)?;
                self.put(Node::Lam(x, body))
            }
            Node::Pi { dom, var, cod } => {
                let (dom, cod) = (self.subst(dom, map)?, self.subst_beneath(var, cod, map)?);
                self.put(Node::Pi { dom, var, cod })
            }
            Node::Data(s, ps, is) => {
                let (ps, is) = (self.subst_all(&ps, map)?, self.subst_all(&is, map)?);
                self.put(Node::Data(s, ps, is))
            }
            Node::Con(c, fields) => {
                let fields = self.subst_all(&fields, map)?;
                self.con_at(c, fields)?
            }
            Node::Cof(face) => {
                let face = self.face_under(face, map);
                self.put(Node::Cof(face))
            }
            Node::Proofs(face) => {
                let face = self.face_under(face, map);
                self.put(Node::Proofs(face))
            }
            Node::Ext {
                dims,
                family,
                faces,
            } => {
                let map = Model::but_for(map, &dims);
                let family = self.subst(family, &map)?;
                let mut under = Vec::new();
                for (face, value) in faces {
                    under.push((self.face_under(face, &map), self.subst(value, &map)?));
                }
                self.put(Node::Ext {
                    dims,
                    family,
                    faces: under,
                })
            }
            Node::ExtLam(dims, body) => {
                let map = Model::but_for(map, &dims);
                let body = self.subst(body, &map)?;
                self.put(Node::ExtLam(dims, body))
            }
            Node::ExtApp(e, dims) => {
                let (e, dims) = (self.subst(e, map)?, self.subst_all(&dims, map)?);
                self.ext_app_value(e, &dims)?
            }
            Node::Coe(c) => {
                let (from, to) = (self.subst(c.from, map)?, self.subst(c.to, map)?);
                let (line, of) = (
                    self.subst_beneath(c.dim, c.line, map)?,
                    self.subst(c.of, map)?,
                );
                self.coe_value(from, to, c.dim, line, of)?
            }
            Node::Sub { ty, faces } => {
                let ty = self.subst(ty, map)?;
                let mut under = Vec::new();
                for (face, value) in faces {
                    under.push((self.face_under(face, map), self.subst(value, map)?));
                }
                self.put(Node::Sub { ty, faces: under })
            }
            Node::InS(v) => {
                let v = self.subst(v, map)?;
                self.put(Node::InS(v))
            }
            Node::OutS(x) => {
                let x = self.subst(x, map)?;
                self.out_value(x)?
            }
            Node::Record(r, ps) => {
                let ps = self.subst_all(&ps, map)?;
                self.put(Node::Record(r, ps))
            }
            Node::Tuple(fields) => {
                let fields = self.subst_all(&fields, map)?;
                self.put(Node::Tuple(fields))
            }
            Node::Proj(p, k) => {
                let p = self.subst(p, map)?;
                self.proj_value(p, k)
            }
            Node::J {
                solved,
                ty,
                a,
                motive,
                base,
                b,
                q,
            } => {
                let parts = self.subst_all(&[ty, a, motive, base, b, q], map)?;
                self.j_value(
                    solved, parts[0], parts[1], parts[2], parts[3], parts[4], parts[5],
                )
            }
            Node::Elim(e) => {
                let e = ElimNode {
                    sort: e.sort,
                    ps: self.subst_all(&e.ps, map)?,
                    motive: self.subst(e.motive, map)?,
                    siblings: {
                        let mut out = Vec::new();
                        for (s, p) in &e.siblings {
                            out.push((*s, self.subst(*p, map)?));
                        }
                        out
                    },
                    level: e.level,
                    methods: self.subst_all(&e.methods, map)?,
                    indices: self.subst_all(&e.indices, map)?,
                    scrutinee: self.subst(e.scrutinee, map)?,
                };
                self.elim_value(e)?
            }
            Node::Prim(prim, s, args) => {
                let args = self.subst_all(&args, map)?;
                self.prim_value(prim, s, args)?
            }
            Node::Sigma(fields) => {
                let mut out = Vec::new();
                for (x, ty) in fields {
                    out.push((x, self.subst(ty, map)?));
                }
                self.put(Node::Sigma(out))
            }
            Node::Universe(_)
            | Node::Unit(_)
            | Node::Pretype
            | Node::Interval
            | Node::Dim(_)
            | Node::Cofibrations
            | Node::Proof
            | Node::Meta(_)
            | Node::Opaque(_) => v,
        })
    }

    /// A substitution beneath binders: they are bound there, and are not replaced.
    fn but_for(map: &[(VarId, Val)], binders: &[VarId]) -> Vec<(VarId, Val)> {
        (map.iter().filter(|(x, _)| !binders.contains(x)))
            .copied()
            .collect()
    }

    /// A constructor applied. **A path constructor computes where a declared face holds:** `loop 0` IS `base`.
    fn con_at(&mut self, c: ConId, args: Vec<Val>) -> Ask<Val> {
        let info = &self.cons[c.0 as usize];
        if info.dims.is_empty() {
            return Ok(self.put(Node::Con(c, args)));
        }
        let map: Vec<(VarId, Val)> = (info.fields.iter().chain(&info.dims).copied())
            .zip(args.iter().copied())
            .collect();
        for (face, value, _) in info.faces.clone() {
            let face = self.face_under(face, &map);
            if self.face_is_top(face) {
                return self.subst(value, &map);
            }
        }
        Ok(self.put(Node::Con(c, args)))
    }

    /// `coe from to (dim. line) of`. At a constructor each field is carried, along its own type at the earlier fields on their way.
    fn coe_value(&mut self, from: Val, to: Val, dim: VarId, line: Val, of: Val) -> Ask<Val> {
        self.tick()?;
        if self.one_dimension(from, to) {
            return Ok(of);
        }
        if let Node::Data(sort, ps, indices) = self.node(line).clone()
            && indices.is_empty()
        {
            if ps.is_empty() {
                return Ok(of);
            }
            if let Node::Con(c, mut args) = self.node(of).clone() {
                let tele = self.cons[c.0 as usize].fields.clone();
                let base = self.params_of_data(sort, &ps);
                let (at, mut on_the_way) = (self.var_value(dim), Vec::new());
                for arg in args.iter_mut().take(tele.len()) {
                    let ty = self.entry_type(&tele, &base, &on_the_way)?;
                    // (within a field `to` is `at` already: carried twice there too, a list would take 2ⁿ steps)
                    let carried = self.coe_value(from, to, dim, ty, *arg)?;
                    on_the_way.push(match self.one_dimension(to, at) {
                        true => carried,
                        false => self.coe_value(from, at, dim, ty, *arg)?,
                    });
                    *arg = carried;
                }
                return self.con_at(c, args);
            }
        }
        Ok(self.put(Node::Coe(Rc::new(CoeNode {
            from,
            to,
            dim,
            line,
            of,
        }))))
    }

    /// `e @ r̄`. At a `⟨ī⟩ t` it computes; **at a neutral it is the boundary's value where a face of e's type holds
    /// at r̄**, which is why the model must know a neutral's type.
    fn ext_app_value(&mut self, e: Val, dims: &[Val]) -> Ask<Val> {
        if let Node::ExtLam(xs, body) = self.node(e).clone() {
            let map: Vec<(VarId, Val)> = xs.into_iter().zip(dims.iter().copied()).collect();
            return self.subst(body, &map);
        }
        if let Some(ty) = self.type_of_neutral(e)?
            && let Node::Ext {
                dims: xs, faces, ..
            } = self.node(ty).clone()
        {
            let map: Vec<(VarId, Val)> = xs.into_iter().zip(dims.iter().copied()).collect();
            for (face, value) in faces {
                let face = self.face_under(face, &map);
                if self.face_is_top(face) {
                    return self.subst(value, &map);
                }
            }
        }
        Ok(self.put(Node::ExtApp(e, dims.to_vec())))
    }

    /// An element of a subtype as one of the type beneath: what went in comes out; a neutral is the boundary's value
    /// where a face of its type holds.
    fn out_value(&mut self, x: Val) -> Ask<Val> {
        if let Node::InS(v) = *self.node(x) {
            return Ok(v);
        }
        // (a variable's type is kept as it was declared: the faces that are assumed are put through it here. A
        // subtype's faces, unlike an extension type's, name the dimensions of the context.)
        if let Some(ty) = self.type_of_neutral(x)? {
            let ty = self.forced(ty)?;
            if let Node::Sub { faces, .. } = self.node(ty).clone()
                && let Some((_, value)) = faces.iter().find(|(face, _)| self.face_is_top(*face))
            {
                return Ok(*value);
            }
        }
        Ok(self.put(Node::OutS(x)))
    }

    /// How many arguments a derived definition takes before it can compute.
    fn arity(&self, prim: Prim, s: SortId) -> usize {
        let d = &self.data[s.0 as usize];
        let sorts = d.signature.len();
        match prim {
            Prim::NoConfusion(_) => d.params.len() + 4,
            Prim::Ap(c) => d.params.len() + 3 * self.cons[c.0 as usize].fields.len(),
            Prim::Below(_) => d.params.len() + sorts + d.indices.len() + 1,
            Prim::RecBelow(_) | Prim::BelowValue(_) => {
                d.params.len() + 2 * sorts + d.indices.len() + 1
            }
        }
    }

    fn is_refl(&self, v: Val) -> bool {
        matches!(self.node(v), Node::Con(..))
    }

    /// A derived definition at arguments: it computes by 9.6's equations where it has all its
    /// arguments and the one that it looks at has a head; otherwise it stands as it is.
    fn prim_value(&mut self, prim: Prim, s: SortId, args: Vec<Val>) -> Ask<Val> {
        self.tick()?;
        if args.len() < self.arity(prim, s) {
            return Ok(self.put(Node::Prim(prim, s, args)));
        }
        let params = self.data[s.0 as usize].params.len();
        // (`ap_c` of a constructor with no field, at a type with no parameter, takes no argument)
        let last = args.last().copied().unwrap_or(Val(0));
        match prim {
            Prim::Ap(c) => {
                let fields = self.cons[c.0 as usize].fields.len();
                if args[params + 2 * fields..].iter().all(|q| self.is_refl(*q)) {
                    return Ok(self.put(Node::Con(prelude::REFL, Vec::new())));
                }
            }
            Prim::NoConfusion(_) => {
                if let (true, Node::Con(_, fields)) =
                    (self.is_refl(last), self.node(args[params + 1]).clone())
                {
                    let refl = self.put(Node::Con(prelude::REFL, Vec::new()));
                    let (k, k_value) = self.generic("k", args[params]);
                    let body = self.app_all(k_value, &vec![refl; fields.len() + 1])?;
                    return Ok(self.put(Node::Lam(k, body)));
                }
            }
            Prim::RecBelow(level) => {
                let before = params + 2 * self.data[s.0 as usize].signature.len();
                let step = args[before - 1];
                let below = self.prim_value(Prim::BelowValue(level), s, args.clone())?;
                let mut to = args[before..].to_vec();
                to.push(below);
                return self.app_all(step, &to);
            }
            Prim::Below(level) | Prim::BelowValue(level) => {
                if let Node::Con(c, fields) = self.node(last).clone() {
                    // what stands before the indices: ps and P̄, or ps, P̄ and F̄
                    let head =
                        args[..args.len() - 1 - self.data[s.0 as usize].indices.len()].to_vec();
                    let base = self.params_of_data(s, &args[..params]);
                    let tele = self.cons[c.0 as usize].fields.clone();
                    let as_a_type = matches!(prim, Prim::Below(_));
                    let mut listed = Vec::new();
                    for k in 0..fields.len() {
                        let ty = self.entry_type(&tele, &base, &fields[..k])?;
                        let Some(its) = self.end_of(self.vars[tele[k].0 as usize].ty, s) else {
                            continue;
                        };
                        let signature = &self.data[s.0 as usize].signature;
                        let place =
                            |sort| signature.iter().position(|t| *t == sort).expect("in it");
                        let (motive, mut head) = (params + place(its), head.clone());
                        // (a sort takes its own step last, the others' in the signature's order)
                        if let (false, Some(own)) = (as_a_type, head.pop_if(|_| !as_a_type)) {
                            let steps = params + signature.len();
                            head.insert(steps + place(s), own);
                            let own = head.remove(steps + place(its));
                            head.push(own);
                        }
                        // first `P z` (or the function at z), then the `Below` (or the `below`) of z
                        for whole in [false, true] {
                            let one = self.over_a_field(
                                fields[k],
                                ty,
                                &mut |m, mut at, part| {
                                    at.push(part);
                                    match (as_a_type, whole) {
                                        (true, false) => m.app_all(head[motive], &at),
                                        (false, false) => m.prim_value(
                                            Prim::RecBelow(level),
                                            its,
                                            [&head[..], &at[..]].concat(),
                                        ),
                                        (_, true) => {
                                            m.prim_value(prim, its, [&head[..], &at[..]].concat())
                                        }
                                    }
                                },
                                as_a_type,
                            )?;
                            listed.push(one);
                        }
                    }
                    return Ok(if as_a_type && listed.is_empty() {
                        let level = level.max(self.data[s.0 as usize].level);
                        self.put(Node::Unit(level))
                    } else if as_a_type {
                        self.sigma_value(listed)
                    } else {
                        self.put(Node::Tuple(listed))
                    });
                }
            }
        }
        Ok(self.put(Node::Prim(prim, s, args)))
    }

    fn app_all(&mut self, mut f: Val, args: &[Val]) -> Ask<Val> {
        for a in args {
            f = self.app_value(f, *a)?;
        }
        Ok(f)
    }

    /// The eliminator computes at a constructor: the method, applied to the fields, each recursive
    /// field followed by its hypothesis (9.4's second row).
    fn elim_value(&mut self, e: ElimNode) -> Ask<Val> {
        self.tick()?;
        let Node::Con(c, mut fields) = self.node(e.scrutinee).clone() else {
            return Ok(self.put(Node::Elim(Rc::new(e))));
        };
        let position = self.listed_cons(&e).iter().position(|d| *d == c);
        let mut term = e.methods[position.expect("a constructor of the eliminator's type")];
        let base = self.params_of_data(e.sort, &e.ps);
        let tele = self.cons[c.0 as usize].fields.clone();
        // (a path constructor's method is, under its fields, an element of an extension type: 14.2)
        let dims = fields.split_off(tele.len());
        for k in 0..fields.len() {
            term = self.app_value(term, fields[k])?;
            let ty = self.entry_type(&tele, &base, &fields[..k])?;
            if let Some(member) = self.end_of(self.vars[tele[k].0 as usize].ty, e.sort) {
                let at_member = self.turned_to(&e, member);
                let hypothesis = self.over_a_field(
                    fields[k],
                    ty,
                    &mut |m, indices, part| match &at_member {
                        Some(e) => m.elim_value(ElimNode {
                            indices,
                            scrutinee: part,
                            ..e.clone()
                        }),
                        // a sort with no member: the padded motive's one element
                        None => Ok(m.put(Node::Tuple(Vec::new()))),
                    },
                    false,
                )?;
                term = self.app_value(term, hypothesis)?;
            }
        }
        if dims.is_empty() {
            return Ok(term);
        }
        self.ext_app_value(term, &dims)
    }

    /// What the eliminator makes of a declared face's value, in the type of a path constructor's method
    /// (14.2): the boundary is made of the methods ALREADY GIVEN and of the method's own hypotheses. A
    /// recursive field z, bare or applied, goes to its hypothesis; an earlier constructor applied goes to its
    /// method, at the images of its own recursive fields; anything else (a composite, a constructor whose
    /// method is not given yet) is opaque.
    fn image(&mut self, e: &ElimNode, hypotheses: &[(VarId, Val)], v: Val) -> Ask<Val> {
        self.tick()?;
        let (mut head, mut spine) = (v, Vec::new());
        while let Node::App(f, a) = *self.node(head) {
            spine.push(a);
            head = f;
        }
        if let Node::Var(z) = *self.node(head)
            && let Some((_, h)) = hypotheses.iter().find(|(field, _)| *field == z)
        {
            spine.reverse();
            return self.app_all(*h, &spine);
        }
        let opaque = |m: &mut Model| {
            let print = format!("(the image of {})", m.show(v));
            Ok(m.put(Node::Opaque(print.into())))
        };
        let Node::Con(c, mut fields) = self.node(v).clone() else {
            return opaque(self);
        };
        let position = self.listed_cons(e).iter().position(|d| *d == c);
        let Some(mut term) = position.and_then(|k| e.methods.get(k).copied()) else {
            return opaque(self);
        };
        let own = self.cons[c.0 as usize].sort;
        let base = self.params_of_data(own, &e.ps);
        let tele = self.cons[c.0 as usize].fields.clone();
        let dims = fields.split_off(tele.len());
        for k in 0..fields.len() {
            term = self.app_value(term, fields[k])?;
            if self.ends_in(self.vars[tele[k].0 as usize].ty, own) {
                let ty = self.entry_type(&tele, &base, &fields[..k])?;
                let hypothesis = self.over_a_field(
                    fields[k],
                    ty,
                    &mut |m, _, part| m.image(e, hypotheses, part),
                    false,
                )?;
                term = self.app_value(term, hypothesis)?;
            }
        }
        if dims.is_empty() {
            return Ok(term);
        }
        self.ext_app_value(term, &dims)
    }

    /// Whether a field's type ends in X, after its own binders: the field is recursive (11.2). **It is
    /// asked of the DECLARED type:** at `Vec (Vec A m) n` the field `x : A` has a type that ends in
    /// `Vec`, and is not recursive.
    fn ends_in(&self, ty: Val, sort: SortId) -> bool {
        self.end_of(ty, sort).is_some()
    }

    /// The sort of X's signature in which a field's declared type ends, if it ends in one.
    fn end_of(&self, mut ty: Val, sort: SortId) -> Option<SortId> {
        while let Node::Pi { cod, .. } = self.node(ty) {
            ty = *cod;
        }
        match self.node(ty) {
            Node::Data(s, ..) if self.data[sort.0 as usize].signature.contains(s) => Some(*s),
            _ => None,
        }
    }

    /// For each of `sorts` what is `given`, or `body` under a λ for each of its indices and `more`.
    fn padded(
        &mut self,
        sorts: &[SortId],
        given: &[(SortId, Rc<Term>)],
        more: usize,
        body: Rc<Term>,
    ) -> Vec<Rc<Term>> {
        let each = |s: &SortId| match given.iter().find(|it| it.0 == *s) {
            Some((_, term)) => term.clone(),
            None => (0..self.data[s.0 as usize].indices.len() + more).fold(body.clone(), |t, _| {
                Rc::new(Term::Lam(self.generic("_", Val(0)).0, t))
            }),
        };
        sorts.iter().map(each).collect()
    }

    /// An eliminator's node from its head, as values.
    fn node_of(
        &mut self,
        head: &ElimHead<M>,
        methods: Vec<Val>,
        indices: Vec<Val>,
        scrutinee: Val,
    ) -> Ask<ElimNode> {
        let mut siblings = Vec::new();
        for (s, p) in &head.siblings {
            siblings.push((*s, self.eval_term(p)?));
        }
        Ok(ElimNode {
            sort: head.sort,
            ps: self.eval_all(&head.ps)?,
            motive: self.eval_term(&head.motive)?,
            siblings,
            level: head.motive_level,
            methods,
            indices,
            scrutinee,
        })
    }

    /// The constructors whose methods an eliminator takes: X's and the listed sorts', in the
    /// signature's declared order.
    fn listed_cons(&self, e: &ElimNode) -> Vec<ConId> {
        (self.data[e.sort.0 as usize].signature.iter())
            .filter(|s| **s == e.sort || e.siblings.iter().any(|(t, _)| t == *s))
            .flat_map(|s| self.data[s.0 as usize].cons.iter().copied())
            .collect()
    }

    /// The same eliminator at another sort of the signature: nothing, if that sort has no motive.
    fn turned_to(&self, e: &ElimNode, member: SortId) -> Option<ElimNode> {
        if member == e.sort {
            return Some(e.clone());
        }
        let motive = e.siblings.iter().find(|(s, _)| *s == member)?.1;
        let siblings = (self.data[e.sort.0 as usize].signature.iter())
            .filter(|s| **s != member)
            .filter_map(|s| {
                if *s == e.sort {
                    Some((*s, e.motive))
                } else {
                    e.siblings.iter().find(|(t, _)| t == s).copied()
                }
            })
            .collect();
        Some(ElimNode {
            sort: member,
            motive,
            siblings,
            ..e.clone()
        })
    }

    /// The motive of a sort of the signature, at indices and an element: `Unit {κ}` where it has none.
    fn motive_at(&mut self, e: &ElimNode, member: SortId, args: &[Val]) -> Ask<Val> {
        match self.turned_to(e, member) {
            Some(e) => self.app_all(e.motive, args),
            None => Ok(self.put(Node::Unit(e.level))),
        }
    }

    /// Goes under a recursive field's own binders w̄ (none, but at an infinitary field), and there
    /// hands `at_the_end` the indices v̄ of the field's type and the part `z w̄`. What comes back is
    /// bound over w̄ again: by Π if `as_a_type`, by λ otherwise.
    fn over_a_field(
        &mut self,
        part: Val,
        ty: Val,
        at_the_end: &mut dyn FnMut(&mut Model, Vec<Val>, Val) -> Ask<Val>,
        as_a_type: bool,
    ) -> Ask<Val> {
        match self.node(ty).clone() {
            Node::Pi { dom, var, cod, .. } => {
                let (w, w_value) = self.generic("w", dom);
                let part = self.app_value(part, w_value)?;
                let cod = self.subst(cod, &[(var, w_value)])?;
                let inner = self.over_a_field(part, cod, at_the_end, as_a_type)?;
                Ok(if as_a_type {
                    self.put(Node::Pi {
                        dom,
                        var: w,
                        cod: inner,
                    })
                } else {
                    self.put(Node::Lam(w, inner))
                })
            }
            Node::Data(_, _, indices) => at_the_end(self, indices, part),
            _ => panic!("a recursive field's type ends in a data type"),
        }
    }

    /// The type of c's method (14.2): `(z̄ with each hypothesis after its field) → P ū (c z̄)`; at a path
    /// constructor, `… → (ī : 𝕀) → P ū (c z̄ ī) [ φₖ ↦ the image of the face's value ]` ([`Model::image`]).
    /// `e` is read for its sort, ps, motives and level, and at a path constructor for the methods that it
    /// has so far; c is a constructor of X or of a listed sort.
    fn method_type_value(&mut self, e: &ElimNode, c: ConId) -> Ask<Val> {
        let own = self.cons[c.0 as usize].sort;
        let base = self.params_of_data(own, &e.ps);
        let (tele, target) = {
            let info = &self.cons[c.0 as usize];
            (info.fields.clone(), info.target.clone())
        };
        let (mut binders, mut fields, mut hypotheses) = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..tele.len() {
            let ty = self.entry_type(&tele, &base, &fields)?;
            let name = self.vars[tele[k].0 as usize].name.clone();
            let (z, z_value) = self.generic(&name, ty);
            binders.push(z);
            fields.push(z_value);
            if let Some(member) = self.end_of(self.vars[tele[k].0 as usize].ty, own) {
                let hypothesis = self.over_a_field(
                    z_value,
                    ty,
                    &mut |m, mut args, part| {
                        args.push(part);
                        m.motive_at(e, member, &args)
                    },
                    true,
                )?;
                let (h, h_value) = self.generic(&format!("h_{name}"), hypothesis);
                binders.push(h);
                hypotheses.push((z, h_value));
            }
        }
        let mut map = base;
        map.extend(tele.into_iter().zip(fields.iter().copied()));
        let (declared_dims, declared_faces) = {
            let info = &self.cons[c.0 as usize];
            (info.dims.clone(), info.faces.clone())
        };
        let interval = self.interval();
        let mut dims = Vec::new();
        for i in &declared_dims {
            let name = self.vars[i.0 as usize].name.clone();
            let (j, j_value) = self.generic(&name, interval);
            dims.push(j);
            fields.push(j_value);
            map.push((*i, j_value));
        }
        let mut args = self.subst_all(&target, &map)?;
        args.push(self.con_at(c, fields)?);
        let mut ty = self.motive_at(e, own, &args)?;
        if !dims.is_empty() {
            let mut faces = Vec::new();
            for (face, value, _) in declared_faces {
                let value = self.subst(value, &map)?;
                faces.push((
                    self.face_under(face, &map),
                    self.image(e, &hypotheses, value)?,
                ));
            }
            ty = self.put(Node::Ext {
                dims,
                family: ty,
                faces,
            });
        }
        for var in binders.into_iter().rev() {
            let dom = self.vars[var.0 as usize].ty;
            ty = self.put(Node::Pi { dom, var, cod: ty });
        }
        Ok(ty)
    }

    fn app_value(&mut self, f: Val, a: Val) -> Ask<Val> {
        match *self.node(f) {
            Node::Lam(x, body) => self.subst(body, &[(x, a)]),
            Node::Prim(prim, s, ref args) if args.len() < self.arity(prim, s) => {
                let mut args = args.clone();
                args.push(a);
                self.prim_value(prim, s, args)
            }
            _ => Ok(self.put(Node::App(f, a))),
        }
    }

    fn proj_value(&mut self, p: Val, k: usize) -> Val {
        match self.node(p) {
            Node::Tuple(fields) => fields[k],
            _ => self.put(Node::Proj(p, k)),
        }
    }

    /// Both compute at `refl` (9.1).
    fn j_value(
        &mut self,
        solved: JForm,
        ty: Val,
        a: Val,
        motive: Val,
        base: Val,
        b: Val,
        q: Val,
    ) -> Val {
        match self.node(q) {
            Node::Con(..) => base,
            _ => self.put(Node::J {
                solved,
                ty,
                a,
                motive,
                base,
                b,
                q,
            }),
        }
    }

    /// The type of a × type's next field, at values for the earlier ones.
    fn sigma_field(&mut self, fields: &[(VarId, Val)], earlier: &[Val]) -> Ask<Val> {
        let map: Vec<(VarId, Val)> = fields
            .iter()
            .map(|f| f.0)
            .zip(earlier.iter().copied())
            .collect();
        self.subst(fields[earlier.len()].1, &map)
    }

    /// `Prim.tr A a P b e t : P a`, for `e : Id A a b` and `t : P b`: from `Id`'s index end to its
    /// parameter end. It is `J A a (λ y q. P y → P a) (λ t. t) b e t`, as Prim.antt defines it, and so
    /// computes at `refl`.
    fn tr_value(&mut self, ty: Val, a: Val, family: Val, b: Val, e: Val, t: Val) -> Ask<Val> {
        let (y, y_value) = self.generic("y", ty);
        let id = self.data_value(prelude::ID, vec![ty, a], vec![y_value]);
        let (q, _) = self.generic("q", id);
        let (from, to) = (self.app_value(family, y_value)?, self.app_value(family, a)?);
        let arrow = self.arrow(from, to);
        let over_q = self.lam_value(q, arrow);
        let motive = self.lam_value(y, over_q);
        let (x, x_value) = self.generic("t", to);
        let base = self.lam_value(x, x_value);
        let moved = self.j_value(JForm::J, ty, a, motive, base, b, e);
        self.app_value(moved, t)
    }

    /// 9.6's `Eqs_Φc(s̄ ; t̄)`, the type of its next equation at values for the earlier ones (matches §7,
    /// §6.7): `Id I_k[s̄] s_k C_k`. C_k is t_k, until an earlier field d on which some later field's type
    /// depends has acted: then the whole tail after d is moved along e_d into s̄'s types, as one tuple
    /// (as itself where one field is left), by `Prim.tr`, and C_k is its projection. (The real
    /// definitions name each moved tail, `Y.tail_c_d`; that name unfolds to this.) "Depends" is, in
    /// the model, "the declared type mentions".
    fn eqs_type(
        &mut self,
        con: ConId,
        ps: &[Val],
        s: &[Val],
        t: &[Val],
        earlier: &[Val],
    ) -> Ask<Val> {
        let (sort, tele) = {
            let info = &self.cons[con.0 as usize];
            (info.sort, info.fields.clone())
        };
        let base = self.params_of_data(sort, ps);
        let (k, n) = (earlier.len(), tele.len());
        let mut c = t.to_vec();
        for d in 0..k {
            let later = d + 1..n;
            let depended_on = later
                .clone()
                .any(|j| self.mentions(self.vars[tele[j].0 as usize].ty, &tele[d..=d]));
            if !depended_on {
                continue;
            }
            // P = λ y. the later fields as ONE type, at s̄ before d and y at d
            let ty_d = self.entry_type(&tele, &base, &s[..d])?;
            let (y, y_value) = self.generic("y", ty_d);
            let mut at = s[..d].to_vec();
            at.push(y_value);
            let one = later.len() == 1;
            let tail_ty = if one {
                self.entry_type(&tele, &base, &at)?
            } else {
                let mut fields = Vec::new();
                for _ in later.clone() {
                    let ty = self.entry_type(&tele, &base, &at)?;
                    let (x, x_value) = self.generic("_", ty);
                    fields.push((x, ty));
                    at.push(x_value);
                }
                self.put(Node::Sigma(fields))
            };
            let family = self.lam_value(y, tail_ty);
            let tail = if one {
                c[d + 1]
            } else {
                self.put(Node::Tuple(c[d + 1..].to_vec()))
            };
            let moved = self.tr_value(ty_d, s[d], family, c[d], earlier[d], tail)?;
            for j in later {
                c[j] = if one {
                    moved
                } else {
                    self.proj_value(moved, j - d - 1)
                };
            }
        }
        let ty = self.entry_type(&tele, &base, &s[..k])?;
        Ok(self.data_value(prelude::ID, vec![ty, s[k]], vec![c[k]]))
    }

    /// The types of a declared telescope's variables, one at a time: entry k at `base` and at values
    /// for the earlier entries.
    fn entry_type(&mut self, tele: &[VarId], base: &[(VarId, Val)], earlier: &[Val]) -> Ask<Val> {
        let mut map = base.to_vec();
        map.extend(tele.iter().copied().zip(earlier.iter().copied()));
        let ty = self.vars[tele[earlier.len()].0 as usize].ty;
        self.subst(ty, &map)
    }

    fn params_of_data(&self, s: SortId, ps: &[Val]) -> Vec<(VarId, Val)> {
        self.data[s.0 as usize]
            .params
            .iter()
            .copied()
            .zip(ps.iter().copied())
            .collect()
    }

    fn params_of_record(&self, r: RecId, ps: &[Val]) -> Vec<(VarId, Val)> {
        self.records[r.0 as usize]
            .params
            .iter()
            .copied()
            .zip(ps.iter().copied())
            .collect()
    }

    /// Values with their types along a declared telescope.
    fn typed_along(
        &mut self,
        tele: &[VarId],
        base: &[(VarId, Val)],
        values: &[Val],
    ) -> Ask<Vec<Typed<Val>>> {
        let mut out = Vec::new();
        for k in 0..values.len() {
            let ty = self.entry_type(tele, base, &values[..k])?;
            out.push(Typed {
                value: values[k],
                ty,
            });
        }
        Ok(out)
    }

    /// The type of a neutral. `None`: the model does not know it (an opaque head).
    fn type_of_neutral(&mut self, v: Val) -> Ask<Option<Val>> {
        Ok(match self.node(v).clone() {
            Node::Var(x) => Some(self.vars[x.0 as usize].ty),
            // `Y.no_confusion ps R (c ā) (c b̄) e : (… → R) → R` (9.6): the model does not spell that type, and knows
            // what it gives: so that a stuck one at an extension type R meets R's boundary
            Node::App(f, _)
                if matches!(self.node(f), Node::Prim(prim @ Prim::NoConfusion(_), s, args)
                    if args.len() == self.arity(*prim, *s)) =>
            {
                let Node::Prim(_, s, args) = self.node(f) else {
                    unreachable!("just asked")
                };
                Some(args[self.data[s.0 as usize].params.len()])
            }
            Node::App(f, a) => match self.type_of_neutral(f)? {
                Some(fty) => match *self.node(fty) {
                    Node::Pi { var, cod, .. } => Some(self.subst(cod, &[(var, a)])?),
                    _ => None,
                },
                None => None,
            },
            Node::Proj(p, k) => match self.type_of_neutral(p)? {
                Some(pty) => self.field_type_at(pty, p, k)?,
                None => None,
            },
            Node::ExtApp(e, rs) => match self.type_of_neutral(e)? {
                Some(ety) => match self.node(ety).clone() {
                    Node::Ext { dims, family, .. } => {
                        let map: Vec<(VarId, Val)> = dims.into_iter().zip(rs).collect();
                        Some(self.subst(family, &map)?)
                    }
                    _ => None,
                },
                None => None,
            },
            Node::Coe(c) => Some(self.subst(c.line, &[(c.dim, c.to)])?),
            Node::OutS(x) => match self.type_of_neutral(x)? {
                Some(xty) => match *self.node(xty) {
                    Node::Sub { ty, .. } => Some(ty),
                    _ => None,
                },
                None => None,
            },
            Node::J { motive, b, q, .. } => {
                let at_b = self.app_value(motive, b)?;
                Some(self.app_value(at_b, q)?)
            }
            Node::Elim(e) => {
                let at_indices = self.app_all(e.motive, &e.indices)?;
                Some(self.app_value(at_indices, e.scrutinee)?)
            }
            Node::Prim(prim, s, args) if args.len() == self.arity(prim, s) => {
                let params = self.data[s.0 as usize].params.len();
                match prim {
                    // `Type (κ ⊔ ℓ_Y)`
                    Prim::Below(level) => {
                        let level = level.max(self.data[s.0 as usize].level);
                        Some(self.put(Node::Universe(level)))
                    }
                    Prim::BelowValue(level) => {
                        let mut of = args.clone();
                        let sorts = self.data[s.0 as usize].signature.len();
                        of.drain(params + sorts..params + 2 * sorts);
                        Some(self.prim_value(Prim::Below(level), s, of)?)
                    }
                    Prim::Ap(c) => {
                        let n = self.cons[c.0 as usize].fields.len();
                        let ty = self.put(Node::Data(s, args[..params].to_vec(), Vec::new()));
                        let a = self.put(Node::Con(c, args[params..params + n].to_vec()));
                        let b = self.put(Node::Con(c, args[params + n..params + 2 * n].to_vec()));
                        Some(self.put(Node::Data(prelude::ID, vec![ty, a], vec![b])))
                    }
                    // at two constructors `NoConfusion ps R s t e` is R (9.6)
                    Prim::NoConfusion(_) => {
                        match (self.node(args[params + 1]), self.node(args[params + 2])) {
                            (Node::Con(c, _), Node::Con(d, _)) if c != d => Some(args[params]),
                            _ => None,
                        }
                    }
                    Prim::RecBelow(_) => None,
                }
            }
            _ => None,
        })
    }

    /// The type of the motive that an eliminator has for `sort`, a sort of its signature: `(ȳ : Ξ) → X ps ȳ → Type κ`.
    fn motive_type_value(&mut self, e: &ElimNode, sort: SortId) -> Ask<Val> {
        let base = self.params_of_data(sort, &e.ps);
        let tele = self.data[sort.0 as usize].indices.clone();
        let (mut binders, mut args) = (Vec::new(), Vec::new());
        for y in &tele {
            let ty = self.entry_type(&tele, &base, &args)?;
            let name = self.vars[y.0 as usize].name.clone();
            let (y, y_value) = self.generic(&name, ty);
            binders.push(y);
            args.push(y_value);
        }
        let at = self.put(Node::Data(sort, e.ps.clone(), args));
        binders.push(self.generic("x", at).0);
        let mut ty = self.put(Node::Universe(e.level));
        for var in binders.into_iter().rev() {
            let dom = self.vars[var.0 as usize].ty;
            ty = self.put(Node::Pi { dom, var, cod: ty });
        }
        Ok(ty)
    }

    /// 2.3b: the head of `v`, if `v` is a neutral whose head is a live variable of Δ (`Some`) or an assumed constant, which an
    /// opaque node stands for (`None`), under applications, projections and eliminators alone. What conversion compares
    /// along the spine is put into `parts`, each part with its type, in the spine's order. The outer `None`: `v` is no such
    /// neutral: a head of Γ, an extension application, what comes out of a subtype; a stuck J or derived definition, which the
    /// model keeps as nodes of their own; an argument under a head whose type the model does not know.
    fn inert_spine(
        &mut self,
        v: Val,
        parts: &mut Vec<Typed<Val>>,
        projections_only: &mut bool,
    ) -> Ask<Option<Option<VarId>>> {
        Ok(match self.node(v).clone() {
            Node::Var(x) if self.alive.contains(&x) => Some(Some(x)),
            Node::Opaque(_) => Some(None),
            Node::Proj(p, _) => self.inert_spine(p, parts, projections_only)?,
            Node::App(f, a) => {
                let Some(head) = self.inert_spine(f, parts, projections_only)? else {
                    return Ok(None);
                };
                *projections_only = false;
                let Some(fty) = self.type_of_neutral(f)? else {
                    return Ok(None);
                };
                let Node::Pi { dom, .. } = *self.node(fty) else {
                    return Ok(None);
                };
                let no_term = matches!(
                    self.node(dom),
                    Node::Interval | Node::Cofibrations | Node::Proofs(_)
                );
                if !no_term {
                    parts.push(Typed { value: a, ty: dom });
                }
                Some(head)
            }
            Node::Elim(e) => {
                let Some(head) = self.inert_spine(e.scrutinee, parts, projections_only)? else {
                    return Ok(None);
                };
                *projections_only = false;
                let ty = self.motive_type_value(&e, e.sort)?;
                parts.push(Typed {
                    value: e.motive,
                    ty,
                });
                for (sort, value) in &e.siblings {
                    let ty = self.motive_type_value(&e, *sort)?;
                    parts.push(Typed { value: *value, ty });
                }
                for (k, c) in self.listed_cons(&e).into_iter().enumerate() {
                    let ty = self.method_type_value(&e, c)?;
                    parts.push(Typed {
                        value: e.methods[k],
                        ty,
                    });
                }
                Some(head)
            }
            _ => None,
        })
    }

    /// The type of field k of `p : pty`, the earlier fields being p's own projections.
    fn field_type_at(&mut self, pty: Val, p: Val, k: usize) -> Ask<Option<Val>> {
        if let Node::Sigma(fields) = self.node(pty).clone() {
            let earlier: Vec<Val> = (0..k).map(|i| self.proj_value(p, i)).collect();
            return Ok(Some(self.sigma_field(&fields, &earlier)?));
        }
        let Node::Record(r, ps) = self.node(pty).clone() else {
            return Ok(None);
        };
        let base = self.params_of_record(r, &ps);
        let fields = self.records[r.0 as usize].fields.clone();
        let earlier: Vec<Val> = (0..k).map(|i| self.proj_value(p, i)).collect();
        Ok(Some(self.entry_type(&fields, &base, &earlier)?))
    }
}

// ---------------------------------------------------------------------------------------------
// Conversion: type-directed, with η at records, at the unit type and at functions
// ---------------------------------------------------------------------------------------------

/// What the comparison of two neutrals gives.
enum Neutrals {
    Differ,
    /// They convert, at this type, if the model knows it.
    Convert(Option<Val>),
}

impl Model {
    fn probe(&mut self, ty: Val) -> Val {
        self.generic("probe", ty).1
    }

    fn conv(&mut self, a: Val, b: Val, ty: Val) -> Ask<bool> {
        self.tick()?;
        if a == b {
            return Ok(true);
        }
        match self.node(ty).clone() {
            Node::Record(r, ps) => {
                let base = self.params_of_record(r, &ps);
                let fields = self.records[r.0 as usize].fields.clone();
                let mut earlier = Vec::new();
                for k in 0..fields.len() {
                    let (fa, fb) = (self.proj_value(a, k), self.proj_value(b, k));
                    let fty = self.entry_type(&fields, &base, &earlier)?;
                    if !self.conv(fa, fb, fty)? {
                        return Ok(false);
                    }
                    earlier.push(fa);
                }
                Ok(true)
            }
            Node::Pi { dom, var, cod, .. } => {
                let z = self.probe(dom);
                let (fa, fb) = (self.app_value(a, z)?, self.app_value(b, z)?);
                let cod = self.subst(cod, &[(var, z)])?;
                self.conv(fa, fb, cod)
            }
            Node::Sigma(fields) => {
                let mut earlier = Vec::new();
                for k in 0..fields.len() {
                    let (fa, fb) = (self.proj_value(a, k), self.proj_value(b, k));
                    let fty = self.sigma_field(&fields, &earlier)?;
                    if !self.conv(fa, fb, fty)? {
                        return Ok(false);
                    }
                    earlier.push(fa);
                }
                Ok(true)
            }
            Node::Unit(_) | Node::Proofs(_) => Ok(true),
            Node::Universe(_) => self.conv_types(a, b),
            Node::Interval => Ok(self.one_dimension(a, b)),
            Node::Cofibrations => {
                let (phi, psi) = (self.face_of(a), self.face_of(b));
                Ok(self.faces_are_one(phi, psi))
            }
            // η: two elements of an extension type convert if they do at fresh dimensions
            Node::Ext { dims, family, .. } => {
                let (map, fresh) = self.fresh_for(&dims);
                let (ea, eb) = (
                    self.ext_app_value(a, &fresh)?,
                    self.ext_app_value(b, &fresh)?,
                );
                let family = self.subst(family, &map)?;
                self.conv(ea, eb, family)
            }
            // η: two elements of a subtype convert if they do beneath
            Node::Sub { ty, .. } => {
                let (a, b) = (self.out_value(a)?, self.out_value(b)?);
                self.conv(a, b, ty)
            }
            Node::Meta(m) => self.halt(Halt::Waits(m)),
            Node::Data(s, ps, _) => match (self.node(a).clone(), self.node(b).clone()) {
                (Node::Con(c, mut xs), Node::Con(d, mut ys)) => {
                    if c != d {
                        return Ok(false);
                    }
                    let base = self.params_of_data(s, &ps);
                    let fields = self.cons[c.0 as usize].fields.clone();
                    // (a path constructor's dimensions stand after its fields)
                    let (rs, ss) = (xs.split_off(fields.len()), ys.split_off(fields.len()));
                    let dimensions = rs.iter().zip(&ss).all(|(r, s)| self.one_dimension(*r, *s));
                    Ok(dimensions && self.conv_along(&fields, &base, &xs, &ys)?)
                }
                _ => self.conv_neutral_or_not(a, b),
            },
            _ => self.conv_neutral_or_not(a, b),
        }
    }

    /// Whether two dimensions are one: both in normal form, so 0, 1 or a variable.
    fn one_dimension(&self, r: Val, s: Val) -> bool {
        match (self.node(r), self.node(s)) {
            (Node::Dim(a), Node::Dim(b)) => a == b,
            (Node::Var(i), Node::Var(j)) => i == j,
            _ => false,
        }
    }

    /// A cofibration's value as a face.
    fn face_of(&mut self, phi: Val) -> Face {
        match *self.node(phi) {
            Node::Cof(face) => face,
            Node::Var(x) => self.face_of_a_variable(x),
            _ => panic!("a cofibration is a face or a variable"),
        }
    }

    /// Fresh dimensions for these binders: the substitution, and the dimensions.
    fn fresh_for(&mut self, dims: &[VarId]) -> (Vec<(VarId, Val)>, Vec<Val>) {
        let interval = self.interval();
        let fresh: Vec<Val> = dims.iter().map(|_| self.probe(interval)).collect();
        (
            dims.iter().copied().zip(fresh.iter().copied()).collect(),
            fresh,
        )
    }

    /// Runs `f` under each disjunct of a face in turn, the context restricted to it; all must say yes.
    fn under_each_disjunct(
        &mut self,
        face: Face,
        f: &mut dyn FnMut(&mut Model) -> Ask<bool>,
    ) -> Ask<bool> {
        for disjunct in self.disjuncts(face).clone() {
            let before = self.restricted.clone();
            let more = self.as_a_substitution(&disjunct);
            let answer = self.restrict(more).and_then(|()| f(self));
            self.restricted = before;
            if !answer? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Two lists of values along one declared telescope.
    fn conv_along(
        &mut self,
        tele: &[VarId],
        base: &[(VarId, Val)],
        xs: &[Val],
        ys: &[Val],
    ) -> Ask<bool> {
        for k in 0..xs.len() {
            let ty = self.entry_type(tele, base, &xs[..k])?;
            if !self.conv(xs[k], ys[k], ty)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn conv_neutral_or_not(&mut self, a: Val, b: Val) -> Ask<bool> {
        Ok(matches!(self.conv_neutrals(a, b)?, Neutrals::Convert(_)))
    }

    fn conv_types(&mut self, a: Val, b: Val) -> Ask<bool> {
        self.tick()?;
        if a == b {
            return Ok(true);
        }
        match (self.node(a).clone(), self.node(b).clone()) {
            (Node::Meta(m), _) | (_, Node::Meta(m)) => self.halt(Halt::Waits(m)),
            (Node::Data(s, ps, is), Node::Data(t, qs, js)) => {
                if s != t {
                    return Ok(false);
                }
                let (params, indices) = {
                    let d = &self.data[s.0 as usize];
                    (d.params.clone(), d.indices.clone())
                };
                if !self.conv_along(&params, &[], &ps, &qs)? {
                    return Ok(false);
                }
                let base = self.params_of_data(s, &ps);
                self.conv_along(&indices, &base, &is, &js)
            }
            (Node::Record(r, ps), Node::Record(t, qs)) => {
                let params = self.records[r.0 as usize].params.clone();
                Ok(r == t && self.conv_along(&params, &[], &ps, &qs)?)
            }
            (
                Node::Pi { dom, var, cod },
                Node::Pi {
                    dom: dom2,
                    var: var2,
                    cod: cod2,
                },
            ) => {
                if !self.conv_types(dom, dom2)? {
                    return Ok(false);
                }
                let z = self.probe(dom);
                let (c1, c2) = (
                    self.subst(cod, &[(var, z)])?,
                    self.subst(cod2, &[(var2, z)])?,
                );
                self.conv_types(c1, c2)
            }
            (Node::Sigma(xs), Node::Sigma(ys)) => {
                if xs.len() != ys.len() {
                    return Ok(false);
                }
                let mut earlier = Vec::new();
                for _ in 0..xs.len() {
                    let (x, y) = (
                        self.sigma_field(&xs, &earlier)?,
                        self.sigma_field(&ys, &earlier)?,
                    );
                    if !self.conv_types(x, y)? {
                        return Ok(false);
                    }
                    earlier.push(self.probe(x));
                }
                Ok(true)
            }
            (Node::Universe(l), Node::Universe(k)) | (Node::Unit(l), Node::Unit(k)) => Ok(l == k),
            (Node::Pretype, Node::Pretype)
            | (Node::Interval, Node::Interval)
            | (Node::Cofibrations, Node::Cofibrations) => Ok(true),
            (Node::Proofs(phi), Node::Proofs(psi)) => Ok(self.faces_are_one(phi, psi)),
            (
                Node::Sub { ty, faces },
                Node::Sub {
                    ty: ty2,
                    faces: faces2,
                },
            ) => {
                if faces.len() != faces2.len() || !self.conv_types(ty, ty2)? {
                    return Ok(false);
                }
                for ((phi, u), (psi, w)) in faces.into_iter().zip(faces2) {
                    if !self.faces_are_one(phi, psi) {
                        return Ok(false);
                    }
                    let same = self.under_each_disjunct(phi, &mut |m| {
                        let (u, w, at) = (m.forced(u)?, m.forced(w)?, m.forced(ty)?);
                        m.conv(u, w, at)
                    })?;
                    if !same {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            // The families at fresh dimensions; the boundaries face by face, in order, each value under its face.
            // (The kernel compares boundaries extensionally; the model's are written in one order.)
            (
                Node::Ext {
                    dims,
                    family,
                    faces,
                },
                Node::Ext {
                    dims: dims2,
                    family: family2,
                    faces: faces2,
                },
            ) => {
                if dims.len() != dims2.len() || faces.len() != faces2.len() {
                    return Ok(false);
                }
                let (map, fresh) = self.fresh_for(&dims);
                let map2: Vec<(VarId, Val)> = dims2.into_iter().zip(fresh).collect();
                let (family, family2) = (self.subst(family, &map)?, self.subst(family2, &map2)?);
                if !self.conv_types(family, family2)? {
                    return Ok(false);
                }
                for ((phi, u), (psi, w)) in faces.into_iter().zip(faces2) {
                    let (phi, psi) = (self.face_under(phi, &map), self.face_under(psi, &map2));
                    if !self.faces_are_one(phi, psi) {
                        return Ok(false);
                    }
                    let (u, w) = (self.subst(u, &map)?, self.subst(w, &map2)?);
                    let same = self.under_each_disjunct(phi, &mut |m| {
                        let (u, w, at) = (m.forced(u)?, m.forced(w)?, m.forced(family)?);
                        m.conv(u, w, at)
                    })?;
                    if !same {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => self.conv_neutral_or_not(a, b),
        }
    }

    fn conv_neutrals(&mut self, a: Val, b: Val) -> Ask<Neutrals> {
        self.tick()?;
        Ok(match (self.node(a).clone(), self.node(b).clone()) {
            (Node::Meta(m), _) | (_, Node::Meta(m)) => return self.halt(Halt::Waits(m)),
            (Node::Var(x), Node::Var(y)) if x == y => {
                Neutrals::Convert(Some(self.vars[x.0 as usize].ty))
            }
            (Node::Opaque(x), Node::Opaque(y)) if x == y => Neutrals::Convert(None),
            (Node::App(f, x), Node::App(g, y)) => match self.conv_neutrals(f, g)? {
                Neutrals::Differ => Neutrals::Differ,
                Neutrals::Convert(fty) => {
                    let pi = fty.map(|fty| self.node(fty).clone());
                    match pi {
                        Some(Node::Pi { dom, var, cod, .. }) => {
                            if self.conv(x, y, dom)? {
                                Neutrals::Convert(Some(self.subst(cod, &[(var, x)])?))
                            } else {
                                Neutrals::Differ
                            }
                        }
                        // Under a head whose type the model does not know.
                        _ if self.same(x, y)? => Neutrals::Convert(None),
                        _ => Neutrals::Differ,
                    }
                }
            },
            (Node::Proj(p, i), Node::Proj(q, j)) if i == j => match self.conv_neutrals(p, q)? {
                Neutrals::Convert(Some(pty)) => Neutrals::Convert(self.field_type_at(pty, p, i)?),
                other => other,
            },
            (Node::ExtApp(e, rs), Node::ExtApp(f, ss)) => match self.conv_neutrals(e, f)? {
                Neutrals::Differ => Neutrals::Differ,
                Neutrals::Convert(_)
                    if !rs.iter().zip(&ss).all(|(r, s)| self.one_dimension(*r, *s)) =>
                {
                    Neutrals::Differ
                }
                Neutrals::Convert(_) => Neutrals::Convert(self.type_of_neutral(a)?),
            },
            (Node::Coe(c), Node::Coe(d)) => {
                let ends = [(c.from, d.from), (c.to, d.to)];
                let (map, fresh) = self.fresh_for(&[c.dim]);
                let lines = [
                    self.subst(c.line, &map)?,
                    self.subst(d.line, &[(d.dim, fresh[0])])?,
                ];
                let start = self.subst(c.line, &[(c.dim, c.from)])?;
                if ends.iter().all(|(r, s)| self.one_dimension(*r, *s))
                    && self.conv_types(lines[0], lines[1])?
                    && self.conv(c.of, d.of, start)?
                {
                    Neutrals::Convert(self.type_of_neutral(a)?)
                } else {
                    Neutrals::Differ
                }
            }
            (Node::OutS(x), Node::OutS(y)) => match self.conv_neutrals(x, y)? {
                Neutrals::Differ => Neutrals::Differ,
                Neutrals::Convert(_) => Neutrals::Convert(self.type_of_neutral(a)?),
            },
            (Node::Dim(r), Node::Dim(s)) if r == s => Neutrals::Convert(None),
            (Node::Proof, Node::Proof) => Neutrals::Convert(None),
            (
                Node::J {
                    solved,
                    ty,
                    a,
                    motive,
                    base,
                    b,
                    q,
                },
                Node::J {
                    solved: s2,
                    ty: ty2,
                    a: a2,
                    motive: m2,
                    base: base2,
                    b: b2,
                    q: q2,
                },
            ) => {
                // The motives are compared at a fresh end and a fresh equation.
                let same = solved == s2
                    && self.conv_types(ty, ty2)?
                    && self.conv(a, a2, ty)?
                    && self.conv(b, b2, ty)?
                    && self.conv_neutral_or_not(q, q2)?;
                if !same {
                    return Ok(Neutrals::Differ);
                }
                let end = self.probe(ty);
                let eq_ty = self.type_of_neutral(q)?.unwrap_or(ty);
                let eq = self.probe(eq_ty);
                let (p1, p2) = (self.app_value(motive, end)?, self.app_value(m2, end)?);
                let (p1, p2) = (self.app_value(p1, eq)?, self.app_value(p2, eq)?);
                if !self.conv_types(p1, p2)? {
                    return Ok(Neutrals::Differ);
                }
                let refl = self.put(Node::Con(prelude::REFL, Vec::new()));
                let at_a = self.app_value(motive, a)?;
                let base_ty = self.app_value(at_a, refl)?;
                if !self.conv(base, base2, base_ty)? {
                    return Ok(Neutrals::Differ);
                }
                let at_b = self.app_value(motive, b)?;
                Neutrals::Convert(Some(self.app_value(at_b, q)?))
            }
            (Node::Prim(p, s, xs), Node::Prim(q, t, ys)) => {
                if p != q || s != t || !self.same_all(&xs, &ys)? {
                    return Ok(Neutrals::Differ);
                }
                Neutrals::Convert(self.type_of_neutral(a)?)
            }
            // Two stuck eliminators convert only if their motives, methods and spines do (1.2).
            (Node::Elim(e), Node::Elim(f)) => {
                let params = self.data[e.sort.0 as usize].params.clone();
                let same = e.sort == f.sort
                    && e.siblings.len() == f.siblings.len()
                    && e.siblings.iter().zip(&f.siblings).all(|(a, b)| a.0 == b.0)
                    && self.conv_along(&params, &[], &e.ps, &f.ps)?
                    && self.conv_neutral_or_not(e.scrutinee, f.scrutinee)?;
                if !same {
                    return Ok(Neutrals::Differ);
                }
                // the motives, at fresh indices and a fresh scrutinee
                let base = self.params_of_data(e.sort, &e.ps);
                let tele = self.data[e.sort.0 as usize].indices.clone();
                let mut args = Vec::new();
                for _ in 0..tele.len() {
                    let ty = self.entry_type(&tele, &base, &args)?;
                    args.push(self.probe(ty));
                }
                let at = self.put(Node::Data(e.sort, e.ps.clone(), args.clone()));
                args.push(self.probe(at));
                let (p1, p2) = (
                    self.app_all(e.motive, &args)?,
                    self.app_all(f.motive, &args)?,
                );
                if !self.conv_types(p1, p2)?
                    || !self.conv_along(&tele, &base, &e.indices, &f.indices)?
                {
                    return Ok(Neutrals::Differ);
                }
                for ((s, p1), (_, p2)) in e.siblings.iter().zip(&f.siblings) {
                    let base = self.params_of_data(*s, &e.ps);
                    let tele = self.data[s.0 as usize].indices.clone();
                    let mut args = Vec::new();
                    for _ in 0..tele.len() {
                        let ty = self.entry_type(&tele, &base, &args)?;
                        args.push(self.probe(ty));
                    }
                    let at = self.put(Node::Data(*s, e.ps.clone(), args.clone()));
                    args.push(self.probe(at));
                    let (p1, p2) = (self.app_all(*p1, &args)?, self.app_all(*p2, &args)?);
                    if !self.conv_types(p1, p2)? {
                        return Ok(Neutrals::Differ);
                    }
                }
                for (k, c) in self.listed_cons(&e).into_iter().enumerate() {
                    let ty = self.method_type_value(&e, c)?;
                    if !self.conv(e.methods[k], f.methods[k], ty)? {
                        return Ok(Neutrals::Differ);
                    }
                }
                let at_indices = self.app_all(e.motive, &e.indices)?;
                Neutrals::Convert(Some(self.app_value(at_indices, e.scrutinee)?))
            }
            // "No is given only if it fails whatever ?m is solved by" (16.2).
            _ => match self.blocked(a).or(self.blocked(b)) {
                Some(m) => return self.halt(Halt::Waits(m)),
                None => Neutrals::Differ,
            },
        })
    }

    /// The metavariable on which a value is stuck, if it is stuck on one: down the spine to the head
    /// (2.11: "No rule treats *waits* as *none*").
    fn blocked(&self, v: Val) -> Option<MetaId> {
        match self.node(v) {
            Node::Meta(m) => Some(*m),
            Node::App(f, _) => self.blocked(*f),
            Node::Proj(p, _) | Node::ExtApp(p, _) | Node::OutS(p) => self.blocked(*p),
            Node::J { q, .. } => self.blocked(*q),
            Node::Coe(c) => self.blocked(c.of),
            Node::Elim(e) => self.blocked(e.scrutinee),
            Node::Prim(prim, s, args) if args.len() == self.arity(*prim, *s) => match prim {
                Prim::Ap(c) => {
                    let equations = args.len() - self.cons[c.0 as usize].fields.len();
                    args[equations..].iter().find_map(|q| self.blocked(*q))
                }
                _ => args.last().and_then(|last| self.blocked(*last)),
            },
            _ => None,
        }
    }

    /// Two values whose type the model does not know (an argument of a stuck derived definition):
    /// the same up to the names of binders, with no η.
    fn same(&mut self, a: Val, b: Val) -> Ask<bool> {
        self.tick()?;
        if a == b {
            return Ok(true);
        }
        match (self.node(a).clone(), self.node(b).clone()) {
            (Node::Lam(x, s), Node::Lam(y, t)) => {
                let z = self.probe(self.vars[x.0 as usize].ty);
                let (s, t) = (self.subst(s, &[(x, z)])?, self.subst(t, &[(y, z)])?);
                self.same(s, t)
            }
            (Node::Con(c, xs), Node::Con(d, ys)) if c == d => self.same_all(&xs, &ys),
            (Node::Tuple(xs), Node::Tuple(ys)) => self.same_all(&xs, &ys),
            (Node::ExtLam(xs, s), Node::ExtLam(ys, t)) if xs.len() == ys.len() => {
                let (map, fresh) = self.fresh_for(&xs);
                let map2: Vec<(VarId, Val)> = ys.into_iter().zip(fresh).collect();
                let (s, t) = (self.subst(s, &map)?, self.subst(t, &map2)?);
                self.same(s, t)
            }
            (Node::Cof(phi), Node::Cof(psi)) => Ok(self.faces_are_one(phi, psi)),
            (Node::InS(x), Node::InS(y)) => self.same(x, y),
            (
                Node::Pi { .. }
                | Node::Data(..)
                | Node::Record(..)
                | Node::Sigma(_)
                | Node::Universe(_)
                | Node::Unit(_)
                | Node::Pretype
                | Node::Interval
                | Node::Cofibrations
                | Node::Proofs(_)
                | Node::Ext { .. }
                | Node::Sub { .. },
                _,
            ) => self.conv_types(a, b),
            (
                Node::Lam(..)
                | Node::Con(..)
                | Node::Tuple(_)
                | Node::ExtLam(..)
                | Node::Cof(_)
                | Node::InS(_),
                _,
            ) => Ok(false),
            _ => self.conv_neutral_or_not(a, b),
        }
    }

    fn same_all(&mut self, xs: &[Val], ys: &[Val]) -> Ask<bool> {
        if xs.len() != ys.len() {
            return Ok(false);
        }
        for (x, y) in xs.iter().zip(ys) {
            if !self.same(*x, *y)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether `v` mentions one of `xs`: a look at a spelling, for 6.4's fast yes, the witness's W1
    /// and the declared facts alone.
    fn mentions(&self, v: Val, xs: &[VarId]) -> bool {
        let any = |vs: &[Val]| vs.iter().any(|v| self.mentions(*v, xs));
        let named = |face: Face| self.face_names(face).iter().any(|x| xs.contains(x));
        match self.node(v) {
            Node::Var(x) => xs.contains(x),
            Node::App(f, a) => any(&[*f, *a]),
            Node::Lam(_, body) => self.mentions(*body, xs),
            Node::Pi { dom, cod, .. } => any(&[*dom, *cod]),
            Node::Data(_, ps, is) => any(ps) || any(is),
            Node::Con(_, fields)
            | Node::Tuple(fields)
            | Node::Record(_, fields)
            | Node::Prim(_, _, fields) => any(fields),
            Node::Sigma(fields) => fields.iter().any(|(_, ty)| self.mentions(*ty, xs)),
            Node::Proj(p, _) => self.mentions(*p, xs),
            Node::Cof(face) | Node::Proofs(face) => named(*face),
            Node::Ext { family, faces, .. } => {
                self.mentions(*family, xs)
                    || faces
                        .iter()
                        .any(|(face, value)| named(*face) || self.mentions(*value, xs))
            }
            Node::Sub { ty, faces } => {
                self.mentions(*ty, xs)
                    || faces
                        .iter()
                        .any(|(face, value)| named(*face) || self.mentions(*value, xs))
            }
            Node::ExtLam(_, body) | Node::InS(body) | Node::OutS(body) => self.mentions(*body, xs),
            Node::ExtApp(e, dims) => self.mentions(*e, xs) || any(dims),
            Node::Coe(c) => any(&[c.from, c.to, c.line, c.of]),
            Node::J {
                ty,
                a,
                motive,
                base,
                b,
                q,
                ..
            } => any(&[*ty, *a, *motive, *base, *b, *q]),
            Node::Elim(e) => {
                any(&e.ps)
                    || any(&e.methods)
                    || any(&e.indices)
                    || any(&[e.motive, e.scrutinee])
                    || e.siblings.iter().any(|(_, p)| self.mentions(*p, xs))
            }
            Node::Universe(_)
            | Node::Unit(_)
            | Node::Pretype
            | Node::Interval
            | Node::Dim(_)
            | Node::Cofibrations
            | Node::Proof
            | Node::Meta(_)
            | Node::Opaque(_) => false,
        }
    }

    fn vars_of(seg: &Segment<M>) -> Vec<VarId> {
        seg.entries
            .iter()
            .flat_map(|e| match e {
                SegEntry::Variable(b) => vec![b.var],
                SegEntry::Cube(dims) => dims.iter().map(|d| d.0).collect(),
            })
            .collect()
    }

    /// 2.3's complete finder, below one candidate: whether `v : ty` IS `at`, or a projection path on
    /// it.
    fn find_in(
        &mut self,
        v: Val,
        ty: Val,
        at: Val,
        at_ty: Val,
        path: &mut Vec<FieldId>,
    ) -> Ask<bool> {
        if self.conv_types(at_ty, ty)? && self.conv(v, at, ty)? {
            return Ok(true);
        }
        let fields = match self.node(at_ty) {
            Node::Record(r, _) => Some((*r, self.records[r.0 as usize].fields.len())),
            Node::Sigma(fields) => Some((NO_DECLARATION, fields.len())),
            _ => None,
        };
        if let Some((r, len)) = fields {
            for k in 0..len {
                let part = self.proj_value(at, k);
                let Some(part_ty) = self.field_type_at(at_ty, at, k)? else {
                    continue;
                };
                path.push(FieldId { rec: r, index: k });
                if self.find_in(v, ty, part, part_ty, path)? {
                    return Ok(true);
                }
                path.pop();
            }
        }
        Ok(false)
    }

    /// The element of a type that has one, written by η (17.4, rule 2): a record of such elements, a
    /// function into one. `None`: the type is of no such form.
    fn the_element(&mut self, ty: Val) -> Ask<Option<Val>> {
        self.tick()?;
        Ok(match self.node(ty).clone() {
            Node::Record(r, ps) => {
                let base = self.params_of_record(r, &ps);
                let tele = self.records[r.0 as usize].fields.clone();
                let mut fields = Vec::new();
                for _ in 0..tele.len() {
                    let fty = self.entry_type(&tele, &base, &fields)?;
                    let Some(field) = self.the_element(fty)? else {
                        return Ok(None);
                    };
                    fields.push(field);
                }
                Some(self.put(Node::Tuple(fields)))
            }
            Node::Unit(_) => Some(self.put(Node::Tuple(Vec::new()))),
            Node::Proofs(_) => Some(self.put(Node::Proof)),
            Node::Sigma(types) => {
                let mut fields = Vec::new();
                for _ in 0..types.len() {
                    let fty = self.sigma_field(&types, &fields)?;
                    let Some(field) = self.the_element(fty)? else {
                        return Ok(None);
                    };
                    fields.push(field);
                }
                Some(self.put(Node::Tuple(fields)))
            }
            Node::Pi { dom, var, cod } => {
                let (x, x_value) = self.generic("_", dom);
                let cod = self.subst(cod, &[(var, x_value)])?;
                self.the_element(cod)?
                    .map(|body| self.put(Node::Lam(x, body)))
            }
            _ => None,
        })
    }

    fn walk_along(&mut self, tele: &[VarId], base: &[(VarId, Val)], vs: &[Val]) -> Ask<Vec<Val>> {
        let mut out = Vec::new();
        for k in 0..vs.len() {
            let ty = self.entry_type(tele, base, &vs[..k])?;
            out.push(self.walk(vs[k], Some(ty))?);
        }
        Ok(out)
    }

    /// The witness's walk, as far as a model needs one (17.4): the value, or the type, rebuilt by its
    /// type, with the element written by η for every part at a type with one element (rule 2), so
    /// that what such a part named is named no more. A stuck J, eliminator or derived definition is
    /// left as it is.
    fn walk(&mut self, v: Val, ty: Option<Val>) -> Ask<Val> {
        self.tick()?;
        if let Some(ty) = ty
            && let Some(element) = self.the_element(ty)?
        {
            return Ok(element);
        }
        let ty_node = ty.map(|ty| self.node(ty).clone());
        Ok(match self.node(v).clone() {
            Node::App(f, a) => {
                let dom = match self.type_of_neutral(f)? {
                    Some(fty) => match *self.node(fty) {
                        Node::Pi { dom, .. } => Some(dom),
                        _ => None,
                    },
                    None => None,
                };
                let (f, a) = (self.walk(f, None)?, self.walk(a, dom)?);
                self.app_value(f, a)?
            }
            Node::Proj(p, k) => {
                let p = self.walk(p, None)?;
                self.proj_value(p, k)
            }
            Node::Con(c, fields) => {
                let fields = match ty_node {
                    Some(Node::Data(s, ps, _)) => {
                        let base = self.params_of_data(s, &ps);
                        let tele = self.cons[c.0 as usize].fields.clone();
                        // (a path constructor's dimensions stand after its fields, and are as they are)
                        let (fields, dims) = fields.split_at(tele.len().min(fields.len()));
                        let mut walked = self.walk_along(&tele, &base, fields)?;
                        walked.extend_from_slice(dims);
                        walked
                    }
                    _ => fields
                        .iter()
                        .map(|f| self.walk(*f, None))
                        .collect::<Ask<Vec<Val>>>()?,
                };
                self.put(Node::Con(c, fields))
            }
            Node::Tuple(fields) => {
                let fields = match ty_node {
                    Some(Node::Record(r, ps)) => {
                        let base = self.params_of_record(r, &ps);
                        let tele = self.records[r.0 as usize].fields.clone();
                        self.walk_along(&tele, &base, &fields)?
                    }
                    _ => fields
                        .iter()
                        .map(|f| self.walk(*f, None))
                        .collect::<Ask<Vec<Val>>>()?,
                };
                self.put(Node::Tuple(fields))
            }
            Node::Lam(x, body) => {
                let body = self.walk(body, None)?;
                self.put(Node::Lam(x, body))
            }
            Node::Data(s, ps, is) => {
                let (params, indices) = {
                    let d = &self.data[s.0 as usize];
                    (d.params.clone(), d.indices.clone())
                };
                let ps = self.walk_along(&params, &[], &ps)?;
                let base = self.params_of_data(s, &ps);
                let is = self.walk_along(&indices, &base, &is)?;
                self.put(Node::Data(s, ps, is))
            }
            Node::Record(r, ps) => {
                let params = self.records[r.0 as usize].params.clone();
                let ps = self.walk_along(&params, &[], &ps)?;
                self.put(Node::Record(r, ps))
            }
            Node::Pi { dom, var, cod } => {
                let (dom, cod) = (self.walk(dom, None)?, self.walk(cod, None)?);
                self.put(Node::Pi { dom, var, cod })
            }
            _ => v,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// The interface
// ---------------------------------------------------------------------------------------------

impl Sem for Model {
    type T = M;
    type Here = ();

    fn type_head_plainly(&mut self, ty: Val, _key: Key) -> Ask<TypeHead<M>> {
        self.tick()?;
        let ty = self.forced(ty)?;
        Ok(match self.node(ty).clone() {
            Node::Data(sort, ps, is) => {
                let (params, indices) = {
                    let d = &self.data[sort.0 as usize];
                    (d.params.clone(), d.indices.clone())
                };
                let base = self.params_of_data(sort, &ps);
                TypeHead::Data {
                    sort,
                    levels: Vec::new(),
                    ps: self.typed_along(&params, &[], &ps)?,
                    indices: self.typed_along(&indices, &base, &is)?,
                }
            }
            Node::Record(rec, ps) => {
                let (len, params) = {
                    let r = &self.records[rec.0 as usize];
                    (r.fields.len(), r.params.clone())
                };
                TypeHead::Record {
                    fields: (0..len).map(|index| FieldId { rec, index }).collect(),
                    tele: Tele {
                        of: TeleOf::Record(ty),
                        len,
                    },
                    declared: Some((rec, self.typed_along(&params, &[], &ps)?)),
                }
            }
            Node::Pi { dom, var, cod } => TypeHead::Pi {
                dom: match *self.node(dom) {
                    Node::Interval => Dom::Dimension,
                    Node::Cofibrations => Dom::Cofibration(dom),
                    Node::Proofs(face) => Dom::Proof(dom, face),
                    _ => Dom::Term(dom),
                },
                cod: Clo { var, body: cod },
            },
            Node::Ext { dims, .. } => TypeHead::Ext { dims: dims.len() },
            Node::Interval | Node::Cofibrations | Node::Proofs(_) => TypeHead::Former,
            Node::Sigma(fields) => TypeHead::Record {
                fields: (0..fields.len())
                    .map(|index| FieldId {
                        rec: NO_DECLARATION,
                        index,
                    })
                    .collect(),
                tele: Tele {
                    of: TeleOf::Record(ty),
                    len: fields.len(),
                },
                declared: None,
            },
            Node::Unit(_) => TypeHead::Record {
                fields: Vec::new(),
                tele: Tele {
                    of: TeleOf::Record(ty),
                    len: 0,
                },
                declared: None,
            },
            Node::Universe(_) => TypeHead::Universe,
            Node::Pretype | Node::Sub { .. } => TypeHead::Subtype,
            Node::Meta(m) => return self.halt(Halt::Waits(m)),
            _ => match self.blocked(ty) {
                Some(m) => return self.halt(Halt::Waits(m)),
                None => TypeHead::Stuck,
            },
        })
    }

    fn value_head_plainly(&mut self, v: Typed<Val>, _key: Key) -> Ask<ValueHead<M>> {
        self.tick()?;
        let v = Typed {
            value: self.forced(v.value)?,
            ty: self.forced(v.ty)?,
        };
        if let Some(m) = self.blocked(v.value).or(self.blocked(v.ty)) {
            return self.halt(Halt::Waits(m));
        }
        if let (Node::Con(con, mut fields), Node::Data(s, ps, _)) =
            (self.node(v.value).clone(), self.node(v.ty).clone())
        {
            let base = self.params_of_data(s, &ps);
            let tele = self.cons[con.0 as usize].fields.clone();
            let dims = fields.split_off(tele.len());
            let mut fields = self.typed_along(&tele, &base, &fields)?;
            if dims.is_empty() {
                return Ok(ValueHead::Con { con, fields });
            }
            // 2.3: `pathcon` only where each dimension IS a dimension variable of Δ
            let of_delta =
                |m: &Model, r: &Val| matches!(m.node(*r), Node::Var(i) if m.alive.contains(i));
            if !dims.iter().all(|r| of_delta(self, r)) {
                return Ok(ValueHead::Other);
            }
            let ty = self.interval();
            fields.extend(dims.into_iter().map(|value| Typed { value, ty }));
            return Ok(ValueHead::PathCon { con, fields });
        }
        for x in self.alive.clone() {
            let (at, at_ty) = (self.var_value(x), self.vars[x.0 as usize].ty);
            let mut path = Vec::new();
            if self.find_in(v.value, v.ty, at, at_ty, &mut path)? {
                return Ok(if path.is_empty() {
                    ValueHead::Variable(x)
                } else {
                    ValueHead::Component { of: x, path }
                });
            }
        }
        Ok(ValueHead::Other)
    }

    fn neutral_plainly(&mut self, v: Typed<Val>, _key: Key) -> Ask<Option<Neutral<M>>> {
        self.tick()?;
        let value = self.forced(v.value)?;
        if let Some(m) = self.blocked(value) {
            return self.halt(Halt::Waits(m));
        }
        let (mut parts, mut projections_only) = (Vec::new(), true);
        let head = self.inert_spine(value, &mut parts, &mut projections_only)?;
        Ok(head.map(|at_the_head| Neutral {
            at_the_head,
            along_the_spine: parts,
            projections_only,
        }))
    }

    fn type_is_inert_plainly(&mut self, ty: Val, _key: Key) -> Ask<bool> {
        self.tick()?;
        let ty = self.forced(ty)?;
        if let Some(m) = self.blocked(ty) {
            return self.halt(Halt::Waits(m));
        }
        let head = self.inert_spine(ty, &mut Vec::new(), &mut true)?;
        Ok(head.is_some())
    }

    fn converts_plainly(&mut self, a: Val, b: Val, ty: Val) -> Ask<bool> {
        let (a, b, ty) = (self.forced(a)?, self.forced(b)?, self.forced(ty)?);
        self.conv(a, b, ty)
    }

    fn types_convert_plainly(&mut self, a: Val, b: Val) -> Ask<bool> {
        let (a, b) = (self.forced(a)?, self.forced(b)?);
        self.conv_types(a, b)
    }

    fn sort(&mut self, ty: Val) -> Ask<SortOf<u8>> {
        self.tick()?;
        let ty = self.forced(ty)?;
        Ok(match self.node(ty).clone() {
            Node::Pretype
            | Node::Interval
            | Node::Cofibrations
            | Node::Proofs(_)
            | Node::Sub { .. } => SortOf::Pretype,
            // an extension type stands where its family does
            Node::Ext { dims, family, .. } => {
                let (map, _) = self.fresh_for(&dims);
                let family = self.subst(family, &map)?;
                return self.sort(family);
            }
            Node::Meta(m) => return self.halt(Halt::Waits(m)),
            Node::Universe(l) => SortOf::Kan(l + 1),
            Node::Unit(l) => SortOf::Kan(l),
            // a × type stands at the join of its fields' levels
            Node::Sigma(fields) => {
                let (mut level, mut earlier) = (0, Vec::new());
                for _ in 0..fields.len() {
                    let ty = self.sigma_field(&fields, &earlier)?;
                    match self.sort(ty)? {
                        SortOf::Kan(l) => level = level.max(l),
                        SortOf::Pretype => return Ok(SortOf::Pretype),
                    }
                    earlier.push(self.probe(ty));
                }
                SortOf::Kan(level)
            }
            // "an `Id T a b` has T's level" (9.5)
            Node::Data(prelude::ID, ps, _) => return self.sort(ps[0]),
            Node::Data(s, ..) => SortOf::Kan(self.data[s.0 as usize].level),
            Node::Record(r, _) => SortOf::Kan(self.records[r.0 as usize].level),
            // A function from or into a pretype is at a pretype (15.1).
            Node::Pi { dom, var, cod, .. } => {
                let z = self.probe(dom);
                let cod = self.subst(cod, &[(var, z)])?;
                match (self.sort(dom)?, self.sort(cod)?) {
                    (SortOf::Kan(a), SortOf::Kan(b)) => SortOf::Kan(a.max(b)),
                    _ => SortOf::Pretype,
                }
            }
            _ if self.blocked(ty).is_some() => {
                let m = self.blocked(ty).expect("just asked");
                return self.halt(Halt::Waits(m));
            }
            // A type that is stuck on a variable is a Kan type (15.1).
            _ => match self.type_of_neutral(ty)?.map(|u| self.node(u).clone()) {
                Some(Node::Universe(l)) => SortOf::Kan(l),
                _ => SortOf::Kan(0),
            },
        })
    }

    fn one_element_plainly(&mut self, ty: Val) -> Ask<bool> {
        let ty = self.forced(ty)?;
        let (x, y) = (self.probe(ty), self.probe(ty));
        self.conv(x, y, ty)
    }

    fn lv_absorbs(&mut self, big: u8, small: u8) -> Ask<bool> {
        self.tick()?;
        Ok(big.max(small) == big)
    }

    fn dims_equal(&mut self, a: Val, b: Val) -> Ask<bool> {
        self.tick()?;
        let (a, b) = (self.forced(a)?, self.forced(b)?);
        Ok(self.one_dimension(a, b))
    }

    fn surely_free_of(&mut self, v: Val, seg: &Segment<M>, _key: Key) -> bool {
        !self.mentions(v, &Model::vars_of(seg))
    }

    fn fresh(&mut self, ty: Val, hint: Hint<M>) -> (VarId, Val) {
        let name = self.name_for(hint, "x");
        let x = self.new_var(&name, ty, Zone::Ours);
        self.alive.push(x);
        (x, self.var_value(x))
    }

    fn fresh_dims(&mut self, hints: &[Hint<M>]) -> Vec<(VarId, Val)> {
        let interval = self.interval();
        (hints.iter())
            .map(|hint| {
                let name = self.name_for(*hint, "i");
                let i = self.new_var(&name, interval, Zone::Ours);
                self.alive.push(i);
                (i, self.var_value(i))
            })
            .collect()
    }

    fn scope<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let (alive, restricted) = (self.alive.len(), self.restricted.clone());
        let r = f(self);
        self.alive.truncate(alive);
        self.restricted = restricted;
        r
    }

    /// One disjunct (14.9: a disjunction is the crate's to visit): the context is restricted to it until the
    /// scope ends. `false`: it cannot hold under what is assumed already, and nothing is assumed.
    fn assume(&mut self, face: Face) -> Ask<bool> {
        self.tick()?;
        let face = self.forced_face(face);
        let disjuncts = self.disjuncts(face).clone();
        match disjuncts.as_slice() {
            [] => Ok(false),
            [one] => {
                let more = self.as_a_substitution(one);
                self.restrict(more)?;
                Ok(true)
            }
            _ => panic!("a disjunction is handed over disjunct by disjunct (14.9)"),
        }
    }

    fn copy(&mut self, seg: &Segment<M>) -> Ask<Copied<M>> {
        self.tick()?;
        let (mut puts, mut entries) = (Vec::new(), Vec::new());
        for entry in &seg.entries {
            match entry {
                SegEntry::Variable(b) => {
                    let ty = self.subst(b.ty, &puts)?;
                    let copy = Bound::fresh(self, ty, Hint::Like(b.var));
                    puts.push((b.var, copy.value));
                    entries.push(SegEntry::Variable(copy));
                }
                SegEntry::Cube(dims) => {
                    let hints: Vec<Hint<M>> = dims.iter().map(|d| Hint::Like(d.0)).collect();
                    let copies = self.fresh_dims(&hints);
                    puts.extend(dims.iter().zip(&copies).map(|(d, c)| (d.0, c.1)));
                    entries.push(SegEntry::Cube(copies));
                }
            }
        }
        Ok(Copied {
            rho: Rho::new(puts),
            copies: Segment { entries },
        })
    }

    fn bind(&mut self, puts: &[(VarId, Val)]) -> Rho<M> {
        Rho::new(puts.to_vec())
    }

    fn under(&mut self, v: Val, rho: &Rho<M>) -> Ask<Val> {
        self.subst(v, rho.puts())
    }

    fn under_face(&mut self, face: Face, rho: &Rho<M>) -> Ask<Face> {
        self.tick()?;
        Ok(self.face_under(face, rho.puts()))
    }

    fn inst(&mut self, c: Clo, arg: Val) -> Ask<Val> {
        self.subst(c.body, &[(c.var, arg)])
    }

    fn apply(&mut self, f: Val, arg: Val) -> Ask<Val> {
        self.tick()?;
        self.app_value(f, arg)
    }

    fn ext_apply(&mut self, e: Val, dims: &[Val]) -> Ask<Val> {
        self.tick()?;
        self.ext_app_value(e, dims)
    }

    fn project(&mut self, v: Val, f: FieldId) -> Ask<Val> {
        self.tick()?;
        Ok(self.proj_value(v, f.index))
    }

    fn con(&mut self, c: ConId, _lv: &[u8], _ps: &[Val], fields: &[Val]) -> Val {
        self.con_value(c, fields.to_vec())
    }

    fn tuple(&mut self, _ty: Val, fields: &[Val]) -> Val {
        self.tuple_value(fields.to_vec())
    }

    fn data_type(&mut self, s: SortId, _lv: &[u8], ps: &[Val], indices: &[Val]) -> Val {
        self.data_value(s, ps.to_vec(), indices.to_vec())
    }

    fn id_type(&mut self, level: u8, ty: Val, a: Val, b: Val) -> Val {
        self.hold_the_level("the type of an Id", level, |_| Ok(ty));
        self.data_value(prelude::ID, vec![ty, a], vec![b])
    }

    fn refl_at(&mut self, _ty: Val, _a: Val) -> Val {
        self.con_value(prelude::REFL, Vec::new())
    }

    fn lv_join(&mut self, a: u8, b: u8) -> u8 {
        a.max(b)
    }

    fn tele_type(&mut self, tele: &Tele<M>, earlier: &[Val]) -> Ask<Val> {
        if let TeleOf::Record(ty) = tele.of
            && let Node::Sigma(fields) = self.node(ty).clone()
        {
            return self.sigma_field(&fields, earlier);
        }
        if let TeleOf::Eqs {
            con,
            ps,
            target_fields,
            scrutinee_fields,
            ..
        } = &tele.of
        {
            return self.eqs_type(*con, ps, target_fields, scrutinee_fields, earlier);
        }
        let (vars, base) = self.tele_of(tele);
        self.entry_type(&vars, &base, earlier)
    }

    fn tele_rest(&mut self, tele: &Tele<M>, earlier: &[Val]) -> Ask<Val> {
        if tele.len - earlier.len() == 1 {
            return self.tele_type(tele, earlier);
        }
        // the × type of the later fields: each at fresh binders for those before it
        let (mut values, mut fields) = (earlier.to_vec(), Vec::new());
        for _ in earlier.len()..tele.len {
            let ty = self.tele_type(tele, &values)?;
            let (x, x_value) = self.generic("_", ty);
            fields.push((x, ty));
            values.push(x_value);
        }
        Ok(self.put(Node::Sigma(fields)))
    }

    fn con_tele(&mut self, c: ConId, lv: &[u8], ps: &[Val]) -> Ask<ConTele<M>> {
        self.tick()?;
        let len = self.cons[c.0 as usize].fields.len();
        let of = TeleOf::Fields {
            con: c,
            levels: lv.to_vec(),
            ps: ps.to_vec(),
        };
        Ok(ConTele {
            fields: Tele { of, len },
            dims: self.cons[c.0 as usize].dims.len(),
        })
    }

    fn con_target(&mut self, tele: &ConTele<M>, fields: &[Val]) -> Ask<Vec<Typed<Val>>> {
        self.tick()?;
        let TeleOf::Fields { con, ps, .. } = &tele.fields.of else {
            panic!("a constructor's telescope is its fields'")
        };
        let info = &self.cons[con.0 as usize];
        let (sort, target, vars) = (info.sort, info.target.clone(), info.fields.clone());
        let base = self.params_of_data(sort, ps);
        let mut map = base.clone();
        map.extend(vars.into_iter().zip(fields.iter().copied()));
        let target = self.subst_all(&target, &map)?;
        let indices = self.data[sort.0 as usize].indices.clone();
        self.typed_along(&indices, &base, &target)
    }

    fn ext_at_plainly(&mut self, ty: Val, dims: &[Val], _key: Key) -> Ask<ExtAt<M>> {
        self.tick()?;
        let ty = self.forced(ty)?;
        let Node::Ext {
            dims: xs,
            family,
            faces,
        } = self.node(ty).clone()
        else {
            panic!("no extension type")
        };
        let map: Vec<(VarId, Val)> = xs.into_iter().zip(dims.iter().copied()).collect();
        let mut rows = Vec::new();
        for (face, value) in faces {
            let face = self.face_under(face, &map);
            // a row for each face that can hold here
            if !self.face_is_bottom(face) {
                rows.push((face, self.subst(value, &map)?));
            }
        }
        Ok(ExtAt {
            family: self.subst(family, &map)?,
            faces: rows,
        })
    }

    fn method_type(&mut self, c: ConId, head: &ElimHead<M>, earlier: &[Rc<Term>]) -> Ask<Val> {
        self.tick()?;
        let earlier = self.eval_all(earlier)?;
        let e = self.node_of(head, earlier, Vec::new(), Val(0))?;
        self.method_type_value(&e, c)
    }

    fn eval(&mut self, t: &Rc<Term>) -> Ask<Val> {
        self.tick()?;
        let value = self.eval_term(t)?;
        self.forced(value)
    }

    fn witness_plainly(
        &mut self,
        of: Subject<Val>,
        before: VarId,
        from: &Segment<M>,
        client: Client,
    ) -> Ask<Val> {
        let (value, ty) = match of {
            Subject::Type(ty) => (ty, None),
            Subject::Value(t) => (t.value, Some(t.ty)),
        };
        let found = self.walk(value, ty)?;
        if self.mentions(found, &Model::vars_of(from)) {
            let value = Typed {
                value,
                ty: ty.unwrap_or(value),
            };
            return self.halt(Halt::NoWitness(value, before, client));
        }
        Ok(found)
    }

    /// 17.5's tie (4), on every test of the crate: the model's walk is run beside each answer of "lives
    /// before", and a disagreement is a panic. Where the walk stops (it waits, or the fuel is out)
    /// nothing is told, and the stop is forgotten.
    #[cfg(test)]
    fn lives_before_answered(
        &mut self,
        subject: Subject<Val>,
        _before: VarId,
        from: &Segment<M>,
        yes: bool,
    ) -> Ask<()> {
        let (value, ty) = match subject {
            Subject::Type(ty) => (ty, None),
            Subject::Value(t) => (t.value, Some(t.ty)),
        };
        let stopped_before = self.halted;
        // (6.2 asks of a value's type first: so a value lives before w only if its type does too)
        let both = self.walk(value, ty).and_then(|found| match ty {
            Some(ty) => Ok((found, Some(self.walk(ty, None)?))),
            None => Ok((found, None)),
        });
        match both {
            Ok((found, its_type)) => {
                let names = |m: &Model, v| m.mentions(v, &Model::vars_of(from));
                let has_a_witness =
                    !names(self, found) && !its_type.is_some_and(|ty| names(self, ty));
                assert_eq!(
                    has_a_witness,
                    yes,
                    "17.5, tie (4): the walk and \"lives before\" disagree on {}",
                    self.show(value)
                );
            }
            Err(_) => self.halted = stopped_before,
        }
        Ok(())
    }

    fn a_face_check_waits(
        &mut self,
        _face: Face,
        _found: Val,
        _demanded: Val,
        _goal: Val,
        _at: Span,
    ) -> Waited {
        if !self.sketch || !matches!(self.halted, Some(Halt::Waits(_))) {
            return Waited::Stands;
        }
        self.halted = None;
        self.owed_face_checks += 1;
        Waited::Owed
    }

    fn the_faces_of_a_node<R>(&mut self, checks: impl FnOnce(&mut Self) -> R) -> (R, bool) {
        let before = self.owed_face_checks;
        let answer = checks(self);
        (answer, self.owed_face_checks > before)
    }

    fn stands_for_what_is_owed(
        &mut self,
        whole: Rc<Term>,
        _ty: Rc<Term>,
        _above: (&[VarId], &crate::state::Trail<M>),
        _at: Span,
    ) -> Ask<Rc<Term>> {
        self.stood_for += 1;
        Ok(whole)
    }

    fn probe_stack(&mut self) {
        self.probes += 1;
    }

    fn here(&self) {}

    fn seeking(&self) -> bool {
        if !self.second_run {
            self.unsought.set(true);
        }
        self.second_run
    }

    fn declared(&mut self, s: SortId, _at: Span) -> Ask<Rc<Declared<M>>> {
        self.tick()?;
        Ok(Rc::new(self.declared_facts(s)))
    }

    fn declared_by(&mut self, c: ConId, at: Span) -> Ask<Rc<Declared<M>>> {
        self.declared(self.cons[c.0 as usize].sort, at)
    }

    fn quote(&mut self, v: Val) -> Ask<Rc<Term>> {
        self.tick()?;
        Ok(self.read_back(v))
    }

    /// (A proof's binder is never named: at one this is `*`.)
    fn var(&mut self, x: VarId) -> Rc<Term> {
        Rc::new(match self.node(self.vars[x.0 as usize].ty) {
            Node::Proofs(_) => Term::Proof,
            _ => Term::Var(x),
        })
    }

    fn lam(&mut self, x: VarId, body: Rc<Term>) -> Rc<Term> {
        Rc::new(Term::Lam(x, body))
    }

    fn pi(&mut self, x: VarId, dom: Rc<Term>, cod: Rc<Term>) -> Rc<Term> {
        Rc::new(Term::Pi(x, dom, cod))
    }

    fn product(&mut self, parts: Vec<Rc<Term>>) -> Rc<Term> {
        // (the binders are never named, so their own types are never read)
        let nothing = self.universe_value(0);
        let fields = parts
            .into_iter()
            .map(|ty| (self.generic("_", nothing).0, ty))
            .collect();
        Rc::new(Term::Sigma(fields))
    }

    fn sigma(&mut self, parts: Vec<(VarId, Rc<Term>)>) -> Rc<Term> {
        Rc::new(Term::Sigma(parts))
    }

    fn ext_lam(&mut self, dims: &[VarId], body: Rc<Term>) -> Rc<Term> {
        Rc::new(Term::ExtLam(dims.to_vec(), body))
    }

    fn ext_app(&mut self, e: Rc<Term>, dims: Vec<Rc<Term>>) -> Rc<Term> {
        Rc::new(Term::ExtApp(e, dims))
    }

    fn coe(
        &mut self,
        from: Rc<Term>,
        to: Rc<Term>,
        dim: VarId,
        line: Rc<Term>,
        t: Rc<Term>,
    ) -> Rc<Term> {
        Rc::new(Term::Coe(from, to, dim, line, t))
    }

    fn pi_dim(&mut self, x: VarId, cod: Rc<Term>) -> Rc<Term> {
        Rc::new(Term::Pi(x, Rc::new(Term::Interval), cod))
    }

    fn ext(&mut self, dims: &[VarId], family: Rc<Term>, faces: Vec<(Face, Rc<Term>)>) -> Rc<Term> {
        Rc::new(Term::Ext(dims.to_vec(), family, faces))
    }

    fn app(&mut self, f: Rc<Term>, args: Vec<Rc<Term>>) -> Rc<Term> {
        if args.is_empty() {
            f
        } else {
            Rc::new(Term::App(f, args))
        }
    }

    fn elim(
        &mut self,
        head: &ElimHead<M>,
        methods: Vec<Rc<Term>>,
        indices: Vec<Rc<Term>>,
        scrutinee: Rc<Term>,
    ) -> Rc<Term> {
        self.hold_the_level("an eliminator's motive", head.motive_level, |m| {
            let (ps, motive) = (m.eval_all(&head.ps)?, m.eval_term(&head.motive)?);
            let base = m.params_of_data(head.sort, &ps);
            let tele = m.data[head.sort.0 as usize].indices.clone();
            let mut args = Vec::new();
            for _ in 0..tele.len() {
                let ty = m.entry_type(&tele, &base, &args)?;
                args.push(m.probe(ty));
            }
            let at = m.data_value(head.sort, ps, args.clone());
            args.push(m.probe(at));
            m.app_all(motive, &args)
        });
        Rc::new(Term::Elim {
            sort: head.sort,
            ps: head.ps.clone(),
            motive: head.motive.clone(),
            siblings: head.siblings.clone(),
            level: head.motive_level,
            methods,
            indices,
            scrutinee,
        })
    }

    fn motives(&mut self, head: &ElimHead<M>) -> Vec<Rc<Term>> {
        let own = [(head.sort, head.motive.clone())];
        let given = [&own[..], &head.siblings[..]].concat();
        let unit = Rc::new(Term::Unit(head.motive_level));
        let signature = self.data[head.sort.0 as usize].signature.clone();
        self.padded(&signature, &given, 1, unit)
    }

    fn steps_beside(&mut self, head: &ElimHead<M>, given: &[(SortId, Rc<Term>)]) -> Vec<Rc<Term>> {
        let mut others = self.data[head.sort.0 as usize].signature.clone();
        others.retain(|s| *s != head.sort);
        self.padded(&others, given, 2, Rc::new(Term::Tuple(Vec::new())))
    }

    /// The model has no `let`: it states the same term by a β-redex.
    fn let_in(&mut self, x: VarId, _ty: Rc<Term>, value: Rc<Term>, body: Rc<Term>) -> Rc<Term> {
        Rc::new(Term::App(Rc::new(Term::Lam(x, body)), vec![value]))
    }

    fn renamed(&mut self, pairs: Vec<(VarId, VarId)>, body: Rc<Term>) -> Rc<Term> {
        pairs.into_iter().fold(body, |body, (x, y)| {
            let (ty, value) = (self.var(y), self.var(y));
            self.let_in(x, ty, value, body)
        })
    }

    fn fields_rest_on(&mut self, _: <M as Types>::Record) -> Vec<crate::sem::FieldRests> {
        unreachable!("the model's texts have no record's pattern")
    }

    /// The model has no `let` and no eliminator that is not applied: it states the same function by a β-redex at
    /// `λ ȳ x'. elim_X ps P m̄ ȳ x'`.
    fn let_eliminator(
        &mut self,
        e: VarId,
        _ty: Rc<Term>,
        head: &ElimHead<M>,
        methods: Vec<Rc<Term>>,
        body: Rc<Term>,
    ) -> Rc<Term> {
        // (the binders' own types are never read)
        let nothing = self.universe_value(0);
        let indices = self.data[head.sort.0 as usize].indices.len();
        let binders: Vec<VarId> = (0..=indices)
            .map(|_| self.generic("y", nothing).0)
            .collect();
        let mut at: Vec<Rc<Term>> = binders.iter().map(|y| Rc::new(Term::Var(*y))).collect();
        let scrutinee = at.pop().expect("the scrutinee's binder is the last");
        let applied = self.elim(head, methods, at, scrutinee);
        let eliminator = (binders.iter().rev()).fold(applied, |t, y| Rc::new(Term::Lam(*y, t)));
        Rc::new(Term::App(Rc::new(Term::Lam(e, body)), vec![eliminator]))
    }

    fn j(
        &mut self,
        solved: JForm,
        ty_level: u8,
        motive_level: u8,
        ty: Rc<Term>,
        a: Rc<Term>,
        motive: Rc<Term>,
        base: Rc<Term>,
        b: Rc<Term>,
        q: Rc<Term>,
    ) -> Rc<Term> {
        self.hold_the_level("J's type", ty_level, |m| m.eval_term(&ty));
        self.hold_the_level("J's motive", motive_level, |m| {
            let (ty, motive) = (m.eval_term(&ty)?, m.eval_term(&motive)?);
            let (end, q) = (m.probe(ty), m.probe(ty));
            m.app_all(motive, &[end, q])
        });
        Rc::new(Term::J(solved, [ty, a, motive, base, b, q]))
    }

    fn refl(&mut self) -> Rc<Term> {
        Rc::new(Term::Refl)
    }

    fn con_tm(
        &mut self,
        c: ConId,
        _lv: &[u8],
        _ps: Vec<Rc<Term>>,
        fields: Vec<Rc<Term>>,
    ) -> Rc<Term> {
        Rc::new(Term::Con(c, fields))
    }

    fn proj(&mut self, t: Rc<Term>, f: FieldId) -> Rc<Term> {
        Rc::new(Term::Proj(t, f.index))
    }

    fn proj_nth(&mut self, t: Rc<Term>, n: usize) -> Rc<Term> {
        Rc::new(Term::Proj(t, n))
    }

    fn tuple_tm(&mut self, fields: Vec<Rc<Term>>) -> Rc<Term> {
        Rc::new(Term::Tuple(fields))
    }

    /// `the ty term`; the contract's first half is held.
    fn shared(&mut self, term: Rc<Term>, ty: Rc<Term>) -> Ask<Rc<Term>> {
        assert!(
            self.unbound(&term).is_empty() && self.unbound(&ty).is_empty(),
            "a term that is to be shared names a binder of the crate's that nothing above it binds"
        );
        Ok(self.ascribe(ty, term))
    }

    fn ascribe(&mut self, ty: Rc<Term>, t: Rc<Term>) -> Rc<Term> {
        Rc::new(Term::Ascribe(ty, t))
    }

    fn id(&mut self, level: u8, ty: Rc<Term>, a: Rc<Term>, b: Rc<Term>) -> Rc<Term> {
        self.hold_the_level("the type of an Id", level, |m| m.eval_term(&ty));
        Rc::new(Term::Data(prelude::ID, vec![ty, a, b]))
    }

    fn universe(&mut self, lv: u8) -> Rc<Term> {
        Rc::new(Term::Universe(lv))
    }

    fn unit(&mut self, lv: u8) -> Rc<Term> {
        Rc::new(Term::Unit(lv))
    }

    fn derived(&mut self, s: SortId, which: Derived<M>, lv: &[u8], _at: Span) -> Ask<Rc<Term>> {
        self.tick()?;
        // {ℓ̄ κ}: the model's data types have no ℓ̄, so κ is the last, where there is one
        let level = lv.last().copied().unwrap_or(0);
        let prim = match which {
            Derived::NoConfusion | Derived::NoConfusionAt(_) => Prim::NoConfusion(level),
            Derived::Ap(c) => Prim::Ap(c),
            Derived::Below => Prim::Below(level),
            Derived::RecBelow => Prim::RecBelow(level),
        };
        Ok(Rc::new(Term::Derived(s, prim)))
    }

    fn body(&mut self, leaf: Leaf<M>) -> Ask<Rc<Term>> {
        self.tick()?;
        match self
            .bodies
            .iter()
            .find(|(id, _)| *id == leaf.clause)
            .map(|(_, f)| f.clone())
        {
            // A body is outside the match: to what is elaborated there, a local `elim` say, the
            // match's own binders are of Γ⁺ (section 12).
            Some(f) => {
                let ours = std::mem::take(&mut self.alive);
                self.shelved.push(ours);
                let term = f(self, &leaf);
                self.alive = self.shelved.pop().expect("pushed above");
                term
            }
            None => Ok(Rc::new(Term::Body(leaf.clause))),
        }
    }

    fn states_clauses(&self) -> bool {
        self.states
    }

    fn tests_leaves(&self) -> bool {
        self.tests_leaves
    }

    fn apart(&mut self, check: impl FnOnce(&mut Self)) {
        let before = self.halted.take();
        let (said, call) = (self.said_outside.take(), self.refused_call.take());
        check(self);
        self.halted = before;
        (self.said_outside, self.refused_call) = (said, call);
    }

    fn silent(&mut self, check: Check, clause: ClauseId, why: Silent<Failed<M, ()>>) {
        let name = match why {
            Silent::Met(failed) => failed.into_parts().0.name().to_owned(),
            Silent::TooLong(_) => "TooLong".to_owned(),
        };
        self.silent.push((check, clause, name));
    }

    /// (As the trait's own, it panics where no check is made: so that the crate's tests hold that contract.)
    fn the_function(&mut self, of: FunctionId) -> Rc<Term> {
        assert!(self.a_check_is_made(), "asked only where a check is made");
        match self.opaque.get(of.0 as usize) {
            Some(f) => Rc::new(Term::Var(f.0)),
            // (a test that compiles a function which it made by hand)
            None => Rc::new(Term::Named("the function".into())),
        }
    }

    /// The clause's body as [`Sem::body`] reads it, over the reading's names, with
    /// [`Model::reading_opaque`] set meanwhile.
    fn read_opaque(&mut self, reading: Reading<M>) -> Ask<Rc<Term>> {
        assert!(self.a_check_is_made(), "asked only where a check is made");
        let leaf = Leaf {
            clause: reading.clause,
            against: reading.against,
            names: reading.names,
            blanks: Vec::new(),
            boundary: Vec::new(),
            nodes: Nodes {
                list: Vec::new(),
                label: Label::empty(Form::Statement),
            },
            live: reading.lambda,
            left_out: Vec::new(),
            covers: Vec::new(),
        };
        let before = std::mem::replace(&mut self.reading_opaque, true);
        let term = self.body(leaf);
        self.reading_opaque = before;
        term
    }

    fn to_confirm(&mut self, question: Question<M>, _if_not: Option<Failed<M, ()>>) -> Ask<()> {
        assert!(self.a_check_is_made(), "asked only where a check is made");
        let (ty, _) = question.closed(self)?;
        (self.questions).push((question.clause, ty, question.over.len(), question.check));
        Ok(())
    }

    fn first_stop(&mut self) -> Stopped<M> {
        match self.halted {
            Some(Halt::Limit) => Stopped::limit(Steps),
            Some(Halt::Waits(m)) => Stopped::waits_on(m),
            Some(Halt::Outside) => Stopped::refused_outside(),
            // (the model's walk does not say where it ended: the whole value, and no head)
            Some(Halt::NoWitness(value, before, client)) => Stopped::internal(Fault::NoWitness {
                value,
                before,
                client,
                part: value,
                headed_by: None,
            }),
            None => Stopped::internal(Fault::NothingStopped),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Declared facts (2.8, 19.5): the one place where a declaration's own terms are read
// ---------------------------------------------------------------------------------------------

impl Model {
    /// Whether either check of a clause is on ([`Sem::states_clauses`], [`Sem::tests_leaves`]).
    fn a_check_is_made(&self) -> bool {
        self.states || self.tests_leaves
    }

    /// A binder's name, by its hint; `plain` where there is none.
    fn name_for(&self, hint: Hint<M>, plain: &str) -> String {
        match hint {
            Hint::Like(x) | Hint::Hypothesis(x) => format!("{}'", self.vars[x.0 as usize].name),
            Hint::Field(c, k) => {
                let field = self.cons[c.0 as usize].fields[k];
                self.vars[field.0 as usize].name.clone()
            }
            Hint::Component(f) if f.rec == NO_DECLARATION => format!("c{}", f.index),
            Hint::Component(f) => {
                let field = self.records[f.rec.0 as usize].fields[f.index];
                self.vars[field.0 as usize].name.clone()
            }
            Hint::Index(s, k) => {
                let index = self.data[s.0 as usize].indices[k];
                self.vars[index.0 as usize].name.clone()
            }
            Hint::Binder(clo) => self.vars[clo.var.0 as usize].name.clone(),
            Hint::Equation => "q".to_owned(),
            Hint::Coherence => "α".to_owned(),
            Hint::Below => "H".to_owned(),
            Hint::Eliminator => "elim".to_owned(),
            Hint::Pattern(at, ..) => self
                .words
                .get(at.0 as usize)
                .cloned()
                .unwrap_or_else(|| format!("p{}", at.0)),
            Hint::Nothing => plain.to_owned(),
        }
    }

    fn tele_of(&self, tele: &Tele<M>) -> (Vec<VarId>, Vec<(VarId, Val)>) {
        match &tele.of {
            TeleOf::Record(ty) => {
                let Node::Record(r, ps) = self.node(*ty) else {
                    panic!("no record type")
                };
                (
                    self.records[r.0 as usize].fields.clone(),
                    self.params_of_record(*r, ps),
                )
            }
            TeleOf::Fields { con, ps, .. } => {
                let info = &self.cons[con.0 as usize];
                (info.fields.clone(), self.params_of_data(info.sort, ps))
            }
            TeleOf::Indices { sort, ps, .. } => (
                self.data[sort.0 as usize].indices.clone(),
                self.params_of_data(*sort, ps),
            ),
            TeleOf::Parameters { sort, .. } => {
                (self.data[sort.0 as usize].params.clone(), Vec::new())
            }
            TeleOf::Eqs { .. } => unreachable!("tele_type answers for Eqs itself"),
        }
    }

    fn names_among(&self, v: Val, fields: &[VarId]) -> FieldSet {
        FieldSet::of((0..fields.len()).filter(|&k| self.mentions(v, &fields[k..=k])))
    }

    /// What a declared target holds at a place (3.6, 19.5). `ty` is the place's declared type, as far as
    /// it is known, at generic parameters: it is read only for which record it is.
    fn place_of(&self, v: Val, ty: Option<Val>, fields: &[VarId]) -> Place<M> {
        // a field, or a projection path on one
        let (mut at, mut path) = (v, Vec::new());
        while let Node::Proj(p, k) = self.node(at) {
            path.push(*k);
            at = *p;
        }
        if let Node::Var(x) = self.node(at)
            && let Some(k) = fields.iter().position(|f| f == x)
        {
            // the path's fields are named by the records that the field's declared type runs through
            let mut ty = self.vars[x.0 as usize].ty;
            let mut named = Vec::new();
            for index in path.into_iter().rev() {
                match self.node(ty) {
                    Node::Record(rec, _) => {
                        named.push(FieldId { rec: *rec, index });
                        ty = self.vars[self.records[rec.0 as usize].fields[index].0 as usize].ty;
                    }
                    Node::Sigma(types) => {
                        named.push(FieldId {
                            rec: NO_DECLARATION,
                            index,
                        });
                        ty = types[index].1;
                    }
                    _ => break,
                }
            }
            return Place::Field(k, named);
        }
        match (self.node(v), ty.map(|ty| self.node(ty))) {
            (Node::Con(c, args), _) => {
                let tele = &self.cons[c.0 as usize].fields;
                let places = args
                    .iter()
                    .zip(tele)
                    .map(|(a, z)| self.place_of(*a, Some(self.vars[z.0 as usize].ty), fields))
                    .collect();
                Place::Con(*c, places)
            }
            (Node::Tuple(parts), Some(Node::Sigma(types))) => {
                let places = parts
                    .iter()
                    .zip(types)
                    .enumerate()
                    .map(|(index, (part, (_, ty)))| {
                        let field = FieldId {
                            rec: NO_DECLARATION,
                            index,
                        };
                        (field, self.place_of(*part, Some(*ty), fields))
                    })
                    .collect();
                Place::Record(places)
            }
            // a record's value, its fields named by the declared type of the place
            (Node::Tuple(parts), Some(Node::Record(rec, _))) => {
                let tele = &self.records[rec.0 as usize].fields;
                let places = parts
                    .iter()
                    .zip(tele)
                    .enumerate()
                    .map(|(index, (part, z))| {
                        let ty = Some(self.vars[z.0 as usize].ty);
                        (
                            FieldId { rec: *rec, index },
                            self.place_of(*part, ty, fields),
                        )
                    })
                    .collect();
                Place::Record(places)
            }
            _ => Place::Other {
                names: self.names_among(v, fields),
            },
        }
    }

    fn declared_facts(&self, s: SortId) -> Declared<M> {
        let decl = &self.data[s.0 as usize];
        let cons = decl
            .cons
            .iter()
            .map(|&con| {
                let info = &self.cons[con.0 as usize];
                let mut nth = 0;
                let fields = (0..info.fields.len())
                    .map(|k| {
                        let ty = self.vars[info.fields[k].0 as usize].ty;
                        // the field's type ends in X, after so many binders
                        let (mut end, mut binders) = (ty, 0);
                        while let Node::Pi { cod, .. } = self.node(end) {
                            end = *cod;
                            binders += 1;
                        }
                        let member = match self.node(end) {
                            Node::Data(t, ..) => decl.signature.iter().position(|u| u == t),
                            _ => None,
                        };
                        let recursive = member.map(|member| {
                            nth += 1;
                            Recursive {
                                nth: nth - 1,
                                binders,
                                member,
                            }
                        });
                        FieldDecl {
                            recursive,
                            implicit: info.implicit[k],
                            names: self.names_among(ty, &info.fields),
                        }
                    })
                    .collect();
                ConDecl {
                    con,
                    fields,
                    dims: info.dims.len(),
                    faces: info.faces.iter().map(|(_, _, kind)| *kind).collect(),
                    target: info
                        .target
                        .iter()
                        .zip(&decl.indices)
                        .map(|(t, y)| {
                            self.place_of(*t, Some(self.vars[y.0 as usize].ty), &info.fields)
                        })
                        .collect(),
                }
            })
            .collect();
        let path_constructors =
            (decl.cons.iter()).any(|c| !self.cons[c.0 as usize].dims.is_empty());
        let paths_in_the_signature = (decl.signature.iter())
            .flat_map(|s| &self.data[s.0 as usize].cons)
            .any(|c| !self.cons[c.0 as usize].dims.is_empty());
        let rests_on = crate::sem::rests_on(decl.indices.len(), |k, j| {
            self.mentions(
                self.vars[decl.indices[k].0 as usize].ty,
                &decl.indices[j..=j],
            )
        });
        Declared {
            cons,
            indices: decl.indices.len(),
            rests_on,
            path_constructors,
            paths_in_the_signature,
            signature: decl.signature.clone(),
            in_type_zero: decl.level == 0,
            no_confusion: if paths_in_the_signature {
                Open::ClosedByShape(ClosedBy::PathConstructor)
            } else if (decl.signature.iter()).all(|s| self.data[s.0 as usize].indices.is_empty()) {
                Open::Open
            } else {
                Open::ClosedByShape(ClosedBy::Index)
            },
            below: match paths_in_the_signature && decl.signature.len() > 1 {
                true => Open::ClosedByShape(ClosedBy::Mutual),
                false => decl.below,
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Terms: read-back, evaluation, print
// ---------------------------------------------------------------------------------------------

impl Model {
    fn read_back_all(&self, vs: &[Val]) -> Vec<Rc<Term>> {
        vs.iter().map(|v| self.read_back(*v)).collect()
    }

    fn read_back(&self, v: Val) -> Rc<Term> {
        Rc::new(match self.node(v) {
            Node::Var(x) => Term::Var(*x),
            Node::App(f, a) => Term::App(self.read_back(*f), vec![self.read_back(*a)]),
            Node::Lam(x, body) => Term::Lam(*x, self.read_back(*body)),
            Node::Pi { dom, var, cod, .. } => {
                Term::Pi(*var, self.read_back(*dom), self.read_back(*cod))
            }
            Node::Data(s, ps, is) => {
                let mut args = self.read_back_all(ps);
                args.extend(self.read_back_all(is));
                Term::Data(*s, args)
            }
            Node::Con(c, fields) => Term::Con(*c, self.read_back_all(fields)),
            Node::Record(r, ps) => Term::Record(*r, self.read_back_all(ps)),
            Node::Tuple(fields) => Term::Tuple(self.read_back_all(fields)),
            Node::Proj(p, k) => Term::Proj(self.read_back(*p), *k),
            Node::Universe(l) => Term::Universe(*l),
            Node::Unit(l) => Term::Unit(*l),
            Node::Pretype => Term::Pretype,
            Node::Interval => Term::Interval,
            Node::Dim(end) => Term::Dim(*end),
            Node::Cofibrations => Term::Cofibrations,
            Node::Cof(face) => Term::Cof(*face),
            Node::Proofs(face) => Term::Proofs(*face),
            Node::Proof => Term::Proof,
            Node::Ext {
                dims,
                family,
                faces,
            } => Term::Ext(
                dims.clone(),
                self.read_back(*family),
                (faces.iter())
                    .map(|(face, value)| (*face, self.read_back(*value)))
                    .collect(),
            ),
            Node::ExtLam(dims, body) => Term::ExtLam(dims.clone(), self.read_back(*body)),
            Node::ExtApp(e, dims) => Term::ExtApp(self.read_back(*e), self.read_back_all(dims)),
            Node::Coe(c) => {
                let [from, to, line, of] = [c.from, c.to, c.line, c.of].map(|v| self.read_back(v));
                Term::Coe(from, to, c.dim, line, of)
            }
            Node::Sub { ty, faces } => Term::Sub(
                self.read_back(*ty),
                (faces.iter())
                    .map(|(face, value)| (*face, self.read_back(*value)))
                    .collect(),
            ),
            Node::InS(v) => Term::InS(self.read_back(*v)),
            Node::OutS(x) => Term::OutS(self.read_back(*x)),
            Node::Meta(m) => Term::Meta(*m),
            Node::J {
                solved,
                ty,
                a,
                motive,
                base,
                b,
                q,
            } => Term::J(
                *solved,
                [*ty, *a, *motive, *base, *b, *q].map(|v| self.read_back(v)),
            ),
            Node::Elim(e) => Term::Elim {
                sort: e.sort,
                ps: self.read_back_all(&e.ps),
                motive: self.read_back(e.motive),
                siblings: e
                    .siblings
                    .iter()
                    .map(|(s, p)| (*s, self.read_back(*p)))
                    .collect(),
                level: e.level,
                methods: self.read_back_all(&e.methods),
                indices: self.read_back_all(&e.indices),
                scrutinee: self.read_back(e.scrutinee),
            },
            Node::Prim(prim, s, args) => {
                let head = Rc::new(Term::Derived(*s, *prim));
                if args.is_empty() {
                    return head;
                }
                Term::App(head, self.read_back_all(args))
            }
            Node::Sigma(fields) => Term::Sigma(
                fields
                    .iter()
                    .map(|(x, ty)| (*x, self.read_back(*ty)))
                    .collect(),
            ),
            Node::Opaque(name) => Term::Named(name.clone()),
        })
    }

    fn eval_all(&mut self, ts: &[Rc<Term>]) -> Ask<Vec<Val>> {
        ts.iter().map(|t| self.eval_term(t)).collect()
    }

    fn eval_term(&mut self, t: &Term) -> Ask<Val> {
        Ok(match t {
            Term::Var(x) => self.var_value(*x),
            Term::Lam(x, body) => {
                let body = self.eval_term(body)?;
                self.put(Node::Lam(*x, body))
            }
            Term::Pi(x, dom, cod) => {
                let (dom, cod) = (self.eval_term(dom)?, self.eval_term(cod)?);
                self.put(Node::Pi { dom, var: *x, cod })
            }
            Term::App(f, args) => {
                let mut f = self.eval_term(f)?;
                for a in args {
                    let a = self.eval_term(a)?;
                    f = self.app_value(f, a)?;
                }
                f
            }
            Term::J(solved, parts) => {
                let p = self.eval_all(parts)?;
                self.j_value(*solved, p[0], p[1], p[2], p[3], p[4], p[5])
            }
            Term::Refl => self.put(Node::Con(prelude::REFL, Vec::new())),
            Term::Data(s, args) => {
                let mut ps = self.eval_all(args)?;
                let is = ps.split_off(self.data[s.0 as usize].params.len());
                self.put(Node::Data(*s, ps, is))
            }
            Term::Record(r, ps) => {
                let ps = self.eval_all(ps)?;
                self.put(Node::Record(*r, ps))
            }
            Term::Con(c, fields) => {
                let fields = self.eval_all(fields)?;
                self.con_at(*c, fields)?
            }
            Term::Interval => self.put(Node::Interval),
            Term::Dim(end) => self.put(Node::Dim(*end)),
            Term::Cofibrations => self.put(Node::Cofibrations),
            Term::Cof(face) => self.put(Node::Cof(*face)),
            Term::Proofs(face) => self.put(Node::Proofs(*face)),
            Term::Proof => self.put(Node::Proof),
            Term::Ext(dims, family, faces) => {
                let family = self.eval_term(family)?;
                let mut rows = Vec::new();
                for (face, value) in faces {
                    rows.push((*face, self.eval_term(value)?));
                }
                self.put(Node::Ext {
                    dims: dims.clone(),
                    family,
                    faces: rows,
                })
            }
            Term::ExtLam(dims, body) => {
                let body = self.eval_term(body)?;
                self.put(Node::ExtLam(dims.clone(), body))
            }
            Term::ExtApp(e, dims) => {
                let (e, dims) = (self.eval_term(e)?, self.eval_all(dims)?);
                self.ext_app_value(e, &dims)?
            }
            Term::Coe(r, s, i, line, t) => {
                let (from, to) = (self.eval_term(r)?, self.eval_term(s)?);
                let (line, of) = (self.eval_term(line)?, self.eval_term(t)?);
                self.coe_value(from, to, *i, line, of)?
            }
            Term::Sub(ty, faces) => {
                let ty = self.eval_term(ty)?;
                let mut rows = Vec::new();
                for (face, value) in faces {
                    rows.push((*face, self.eval_term(value)?));
                }
                self.put(Node::Sub { ty, faces: rows })
            }
            Term::InS(t) => {
                let v = self.eval_term(t)?;
                self.put(Node::InS(v))
            }
            Term::OutS(t) => {
                let x = self.eval_term(t)?;
                self.out_value(x)?
            }
            Term::Proj(p, k) => {
                let p = self.eval_term(p)?;
                self.proj_value(p, *k)
            }
            Term::Tuple(fields) => {
                let fields = self.eval_all(fields)?;
                self.put(Node::Tuple(fields))
            }
            Term::Ascribe(_, t) => self.eval_term(t)?,
            Term::Universe(l) => self.put(Node::Universe(*l)),
            Term::Unit(l) => self.put(Node::Unit(*l)),
            Term::Pretype => self.put(Node::Pretype),
            Term::Meta(m) => self.put(Node::Meta(*m)),
            Term::Derived(s, prim) => self.prim_value(*prim, *s, Vec::new())?,
            Term::Sigma(fields) => {
                let mut out = Vec::new();
                for (x, ty) in fields {
                    out.push((*x, self.eval_term(ty)?));
                }
                self.put(Node::Sigma(out))
            }
            Term::Named(name) => self.put(Node::Opaque(name.clone())),
            Term::Elim {
                sort,
                ps,
                motive,
                siblings,
                level,
                methods,
                indices,
                scrutinee,
            } => {
                let mut others = Vec::new();
                for (s, p) in siblings {
                    others.push((*s, self.eval_term(p)?));
                }
                let e = ElimNode {
                    sort: *sort,
                    ps: self.eval_all(ps)?,
                    motive: self.eval_term(motive)?,
                    siblings: others,
                    level: *level,
                    methods: self.eval_all(methods)?,
                    indices: self.eval_all(indices)?,
                    scrutinee: self.eval_term(scrutinee)?,
                };
                self.elim_value(e)?
            }
            // What the model does not compute stands for itself, by its print.
            Term::Body(_) => {
                let print = self.show_term(t);
                self.put(Node::Opaque(print.into()))
            }
        })
    }

    /// A value's print, for a test.
    pub fn show(&self, v: Val) -> String {
        self.show_term(&self.read_back(v))
    }

    /// A term's print, for a test. Every application is in brackets, so that it can be read alone.
    pub fn show_term(&self, t: &Term) -> String {
        let name = |x: &VarId| self.shown_name(*x);
        let names = |xs: &[VarId]| xs.iter().map(name).collect::<Vec<_>>().join(" ");
        let applied = |head: String, args: &[Rc<Term>]| {
            if args.is_empty() {
                return head;
            }
            let args: Vec<String> = args.iter().map(|a| self.show_term(a)).collect();
            format!("({head} {})", args.join(" "))
        };
        match t {
            Term::Var(x) => name(x),
            Term::Lam(x, body) => format!("(λ {}. {})", name(x), self.show_term(body)),
            Term::Pi(x, dom, cod) => {
                format!(
                    "(({} : {}) → {})",
                    name(x),
                    self.show_term(dom),
                    self.show_term(cod)
                )
            }
            Term::App(f, args) => applied(self.show_term(f), args),
            Term::Elim {
                sort,
                ps,
                motive,
                siblings,
                methods,
                indices,
                scrutinee,
                ..
            } => {
                let mut args = ps.clone();
                args.push(motive.clone());
                args.extend(siblings.iter().map(|(_, p)| p.clone()));
                args.extend(methods.iter().cloned());
                args.extend(indices.iter().cloned());
                args.push(scrutinee.clone());
                applied(format!("elim_{}", self.data[sort.0 as usize].name), &args)
            }
            Term::J(JForm::J, parts) => applied("J".to_owned(), parts),
            Term::J(JForm::JPrime, parts) => applied("J'".to_owned(), parts),
            Term::Refl => "refl".to_owned(),
            Term::Data(s, args) => applied(self.data[s.0 as usize].name.clone(), args),
            Term::Record(r, ps) => applied(self.records[r.0 as usize].name.clone(), ps),
            Term::Con(c, fields) => applied(self.cons[c.0 as usize].name.clone(), fields),
            Term::Proj(p, k) => format!("{}.{k}", self.show_term(p)),
            Term::Tuple(fields) => {
                let fields: Vec<String> = fields.iter().map(|f| self.show_term(f)).collect();
                format!("⟨{}⟩", fields.join(" , "))
            }
            Term::Ascribe(ty, t) => format!("(the {} {})", self.show_term(ty), self.show_term(t)),
            Term::Universe(l) => format!("Type{l}"),
            Term::Unit(l) => format!("Unit {{{l}}}"),
            Term::Pretype => "Pre".to_owned(),
            Term::Interval => "𝕀".to_owned(),
            Term::Dim(end) => u8::from(*end).to_string(),
            Term::Cofibrations => "𝔽".to_owned(),
            Term::Cof(face) => format!("({})", self.show_face(*face)),
            Term::Proofs(face) => format!("[ {} ]", self.show_face(*face)),
            Term::Proof => "*".to_owned(),
            Term::Ext(dims, family, faces) => {
                let rows: Vec<String> = (faces.iter())
                    .map(|(face, value)| {
                        format!("{} ↦ {}", self.show_face(*face), self.show_term(value))
                    })
                    .collect();
                format!(
                    "(({} : 𝕀) → {} [ {} ])",
                    names(dims),
                    self.show_term(family),
                    rows.join(" | ")
                )
            }
            Term::Sub(ty, faces) => {
                let rows: Vec<String> = (faces.iter())
                    .map(|(face, value)| {
                        format!("{} ↦ {}", self.show_face(*face), self.show_term(value))
                    })
                    .collect();
                format!("({} [ {} ])", self.show_term(ty), rows.join(" | "))
            }
            Term::Coe(r, s, i, line, t) => {
                let [r, s, line, t] = [r, s, line, t].map(|t| self.show_term(t));
                format!("(coe {r} {s} ({}. {line}) {t})", name(i))
            }
            Term::InS(t) => format!("(in_s {})", self.show_term(t)),
            Term::OutS(t) => format!("(out_s {})", self.show_term(t)),
            Term::ExtLam(dims, body) => format!("(⟨{}⟩ {})", names(dims), self.show_term(body)),
            Term::ExtApp(e, dims) => {
                let dims: Vec<String> = dims.iter().map(|r| self.show_term(r)).collect();
                format!("({} @ {})", self.show_term(e), dims.join(" "))
            }
            Term::Meta(m) => format!("?{}", m.0),
            Term::Derived(s, prim) => {
                let sort = &self.data[s.0 as usize].name;
                match prim {
                    Prim::NoConfusion(_) => format!("{sort}.no_confusion"),
                    Prim::Ap(c) => format!("{sort}.ap_{}", self.cons[c.0 as usize].name),
                    Prim::Below(_) => format!("{sort}.Below"),
                    Prim::RecBelow(_) => format!("{sort}.rec_below"),
                    Prim::BelowValue(_) => format!("{sort}.below"),
                }
            }
            Term::Sigma(fields) => {
                let fields: Vec<String> = fields.iter().map(|(_, ty)| self.show_term(ty)).collect();
                format!("⟪{}⟫", fields.join(" × "))
            }
            Term::Named(name) => name.to_string(),
            Term::Body(c) => format!("body{}", c.0),
        }
    }
}
