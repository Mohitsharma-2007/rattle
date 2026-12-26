// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The state (section 3): `Γ ; Δ ⊢ G` with a label.
//!
//! Γ is everything bound outside the declaration (3.2). It is the implementation's context, and
//! nothing of it stands here: no rule solves, opens or binds again a variable of Γ. Δ is the
//! ordered list of what the declaration itself has bound (3.3), **in the order in which the emitted
//! term binds** (3.9, (iv), which has one exception). Every type, side and present value is held as a value (2.1).
//!
//! A [`State`] goes by value down the recursion: a node hands each of its cases a clone.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::judge::{self, Formed};
use crate::sem::{
    Ask, Asked, Bound, ConDecl, Declared, Dom, FaceKind, FieldRests, FieldSet, Hint, Place,
    Premise, Rho, Rule, SegEntry, Segment, Sem, SortOf, Subject, Typed, Types,
};
use crate::stop::{Asking, finish, settle};
use crate::text::{CallId, Form, Function, Kids, Labels, Pat, PatPlace, PatStep, Plicity};
use crate::why::{
    ClauseAt, EntryKind, Failed, FailedOf, Fault, Hypothesis, HypothesisOf, Invariant, Made,
    Undesigned, Why, WhyEntry,
};

/// A slot (3.5): a position of the written patterns. It is a row of the [`Label`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Slot(pub u32);

/// A node of the tree, in the order in which the path from the root made them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct NodeId(pub u32);

// ---------------------------------------------------------------------------------------------
// 3.3: entries
// ---------------------------------------------------------------------------------------------

/// An entry of Δ (3.3). There is no entry with a value: a solved variable leaves (7.9).
pub enum Entry<T: Types> {
    /// `x : A`.
    Variable(Variable<T>),
    /// `(ī ; φₖ ↦ nₖ)`.
    Cube(Cube<T>),
}

impl<T: Types> Clone for Entry<T> {
    fn clone(&self) -> Self {
        match self {
            Entry::Variable(v) => Entry::Variable(v.clone()),
            Entry::Cube(c) => Entry::Cube(c.clone()),
        }
    }
}

impl<T: Types> Entry<T> {
    /// By what the entry is named in this crate: a variable by itself, a cube by its first
    /// dimension.
    pub fn key(&self) -> T::Var {
        match self {
            Entry::Variable(v) => v.bound.var,
            Entry::Cube(c) => c.dims[0].0,
        }
    }

    /// Every binder of the entry: the variable's, or each dimension of the cube.
    pub fn binders(&self) -> Vec<T::Var> {
        match self {
            Entry::Variable(v) => vec![v.bound.var],
            Entry::Cube(c) => c.dims.iter().map(|d| d.0).collect(),
        }
    }

    /// Of Δᵍ (15.4): its number in the order in which 3.8's rider brought the entries in, from 0.
    pub fn brought_in(&self) -> Option<u32> {
        match self {
            Entry::Variable(v) => match v.role {
                Role::BroughtIn(nth) => Some(nth),
                _ => None,
            },
            Entry::Cube(c) => c.brought_in,
        }
    }

    /// Whether the entry binds `x`: as its variable, or as one of its dimensions.
    pub fn binds(&self, x: T::Var) -> bool {
        match self {
            Entry::Variable(v) => v.bound.var == x,
            Entry::Cube(c) => c.dims.iter().any(|d| d.0 == x),
        }
    }

    /// The variable, if it is one.
    pub fn as_variable(&self) -> Option<&Variable<T>> {
        match self {
            Entry::Variable(v) => Some(v),
            Entry::Cube(_) => None,
        }
    }

    /// The cube, if it is one.
    pub fn as_cube(&self) -> Option<&Cube<T>> {
        match self {
            Entry::Variable(_) => None,
            Entry::Cube(c) => Some(c),
        }
    }

    /// The entry as a [`Segment`] lists it.
    pub fn in_a_segment(&self) -> SegEntry<T> {
        match self {
            Entry::Variable(v) => SegEntry::Variable(v.bound),
            Entry::Cube(c) => SegEntry::Cube(c.dims.clone()),
        }
    }
}

/// A variable of Δ (3.3).
pub struct Variable<T: Types> {
    /// The binder as the emitted term now has it. An entry that is bound again gets a new one, and
    /// is still itself (4.2, 7.9).
    pub bound: Bound<T>,
    /// The sort of its type (15.1). No substitution changes it, so it is asked once.
    pub sort: SortOf<T::Lv>,
    /// What it is. An entry that is bound again keeps its role (7.9).
    pub role: Role<T>,
    /// The pattern place at which it stands, if it stands at one (11.1).
    pub place: Option<PatPlace<T>>,
}
clone_struct!(Variable {
    bound,
    sort,
    role,
    place
});

/// What a variable of Δ is (3.3, 3.7).
pub enum Role<T: Types> {
    /// A binder of the declared telescope (3.8); and a field of a case whose equations are done: "in
    /// the subtree beneath the case they are variables like any other" (3.7).
    /// [`crate::unify::equations`] resets the roles at *yes*.
    Argument,
    /// Of Δᵍ: a binder that 3.8's rider brought in from a pretype goal (15.4). No pattern, no slot. With
    /// its NUMBER in the order of the bringing in, from 0, cubes counted too ([`Cube::brought_in`]); an
    /// entry that is bound again keeps it. A split puts what stays of Δ₂ before what it binds again, so
    /// Δ's present order is not that order, and "the type that was left, Π Δᵍ. G" (15.4) goes by the number.
    BroughtIn(u32),
    /// A field of the case in hand, or a component of one, which is a field in its field's stead
    /// (3.7). It is unsolved: a solved field has left. **Whether a variable is a field "of this case"
    /// is read from [`CaseInHand::fields`] alone;** the role is there for a reader and for a refusal.
    Field {
        /// Its position among the constructor's declared fields.
        position: usize,
        /// The path from the field to this component; empty for the field itself.
        path: Vec<T::Field>,
    },
    /// A hypothesis `h_z` of an `ind` node (11.6). It is no field.
    Hypothesis {
        /// The node.
        node: NodeId,
        /// The position of its field z among the constructor's declared fields.
        field: usize,
    },
    /// A `Below` argument H of a `rec` node (11.7).
    Below {
        /// The node.
        node: NodeId,
    },
    /// A component of an opened variable whose role does not pass to its components (8.1, 8.2).
    Component,
    /// An equation (3.6).
    Equation(Box<Equation<T>>),
    /// A copy of an entry of a node's reach, of Σ° (11.5), or a component of one, which is a copy
    /// of that reach (3.7).
    Copy {
        /// The node.
        node: NodeId,
    },
    /// An index variable ȳₖ of a `rec` node (11.7), or a component of one.
    Index {
        /// The node.
        node: NodeId,
        /// k, from 0.
        position: usize,
    },
}

impl<T: Types> Clone for Role<T> {
    fn clone(&self) -> Self {
        match self {
            Role::Argument => Role::Argument,
            Role::BroughtIn(nth) => Role::BroughtIn(*nth),
            Role::Field { position, path } => Role::Field {
                position: *position,
                path: path.clone(),
            },
            Role::Hypothesis { node, field } => Role::Hypothesis {
                node: *node,
                field: *field,
            },
            Role::Below { node } => Role::Below { node: *node },
            Role::Component => Role::Component,
            Role::Equation(e) => Role::Equation(e.clone()),
            Role::Copy { node } => Role::Copy { node: *node },
            Role::Index { node, position } => Role::Index {
                node: *node,
                position: *position,
            },
        }
    }
}

/// A cube (3.3, 14.1): one or more dimensions, with, for each face, the value that the tree must
/// have there. A dimension argument is a cube with no face.
pub struct Cube<T: Types> {
    /// ī: each dimension's binder, and itself as a value. Never empty.
    pub dims: Vec<(T::Var, T::V)>,
    /// The faces.
    pub faces: Vec<Face<T>>,
    /// Where it came from.
    pub origin: CubeOrigin<T>,
    /// Whether it is a copy, and which rule bound it again last (14.3, 14.5).
    pub copied_by: Option<Asked>,
    /// The pattern place of each dimension, where it stands at one (11.1).
    pub places: Vec<Option<PatPlace<T>>>,
    /// Of Δᵍ: its number in the order of the bringing in ([`Role::BroughtIn`]); a copy keeps it. None at
    /// every other cube.
    pub brought_in: Option<u32>,
}
clone_struct!(Cube {
    dims,
    faces,
    origin,
    copied_by,
    places,
    brought_in
});

/// A face of a cube, with the value there.
pub struct Face<T: Types> {
    /// φₖ: a cofibration in the cube's dimensions, 0 and 1 alone.
    pub face: T::Cof,
    /// nₖ : G, under φₖ, over all of Δ. **It is held applied** (3.3): whatever a rule does to the
    /// goal, it does to this.
    pub value: T::V,
    /// Its kind, fixed when the cube is made (14.1).
    pub kind: FaceKind<T>,
}
copy_type!(Face);

impl<T: Types> Face<T> {
    /// nₖ becomes `f` of it, computed under φₖ, since nₖ is typed there alone. Where φₖ cannot hold nothing reads nₖ, and it stays.
    pub(crate) fn change<S: Sem<T = T>>(
        &mut self,
        s: &mut S,
        f: impl FnOnce(&mut S, T::V) -> Ask<T::V>,
    ) -> Ask<()> {
        let Face { face, value, .. } = *self;
        self.value = s.scope(|s| match s.assume(face)? {
            true => f(s, value),
            false => Ok(value),
        })?;
        Ok(())
    }

    /// φₖ and nₖ under `rho`.
    pub(crate) fn through<S: Sem<T = T>>(&mut self, s: &mut S, rho: &Rho<T>) -> Ask<()> {
        let new = s.under_face(self.face, rho)?;
        self.value = s.under_at_a_face(self.value, (self.face, new), rho)?;
        self.face = new;
        Ok(())
    }
}

/// The three origins of a cube (14.1).
pub enum CubeOrigin<T: Types> {
    /// (a) A path constructor's case (14.2).
    Constructor(T::Con),
    /// (b) A goal whose head form is an extension type, where the clauses write patterns for ī.
    Goal,
    /// (c) A dimension argument of the declared telescope.
    Argument,
}
copy_type!(CubeOrigin);

// ---------------------------------------------------------------------------------------------
// 3.6: equations and target places
// ---------------------------------------------------------------------------------------------

/// What the state keeps of an equation `q : Id T v u` beside its entry's type (3.6).
pub struct Equation<T: Types> {
    /// T. It is homogeneous by the time that the equation comes in hand (7.0).
    pub ty: T::V,
    /// v, *the target's side*, typed at its own side.
    pub target: Typed<T::V>,
    /// u, *the scrutinee's side*, typed at its own side.
    pub scrutinee: Typed<T::V>,
    /// The place of v. An equation that a recursion node puts has none.
    pub place: Option<TargetPlace<T>>,
    /// ℓ, where `T : Type ℓ`: `Id` and J carry it (9.5).
    pub level: T::Lv,
    /// At 7.2's q₂ where three fields or more were left: the record's own fields that q₂ has still to
    /// read, f₂ on. q₂ stands at L, "the × type", whose own fields are others and answer to these by
    /// position; it keeps q's place, and the next part's place is q's followed by the first of
    /// these. Likewise at 7.3's equation between two free fields or more. Empty at every other equation.
    pub later_fields: Vec<TargetStep<T>>,
    /// The index position that it descends from, from 0.
    pub index: usize,
    /// The split or the recursion node that put it, or whose equation it is a part of.
    pub put_by: NodeId,
}
clone_struct!(Equation {
    ty,
    level,
    target,
    scrutinee,
    place,
    later_fields,
    index,
    put_by
});

/// An equation with its binder: what a step has in hand (7.0, 19.3).
pub struct EquationAt<T: Types> {
    /// q, at its emitted type.
    pub q: Bound<T>,
    /// The two sides, T and the place.
    pub equation: Equation<T>,
}
clone_struct!(EquationAt { q, equation });

/// A target place of a constructor (3.6): an index position followed by a path of steps.
pub struct TargetPlace<T: Types> {
    /// The index position. **From 0** here, where 3.6 counts from 1.
    pub index: usize,
    /// The path.
    pub path: TargetPath<T>,
}
clone_struct!(TargetPlace { index, path });

/// The path of a target place. A place shares with the places beneath it what they have in common: each Heads or Record
/// step gives its parts' equations the place one step longer (7.2, 7.7), and every step's record keeps its equation. So a
/// chain of n such steps holds n nodes, where a separate list for each path would hold the square of that.
pub struct TargetPath<T: Types> {
    last: Option<Rc<TargetPathNode<T>>>,
    len: usize,
}
clone_struct!(TargetPath { last, len });

struct TargetPathNode<T: Types> {
    step: TargetStep<T>,
    before: Option<Rc<TargetPathNode<T>>>,
    /// What [`ConDecl::at_place`] found down to here, for the constructor that it was last asked of: so a place one step
    /// longer than one that has been asked about costs one step, and not the whole path again.
    walked: RefCell<Option<(T::Con, Walked<T>)>>,
}

/// How far a declared target goes along a path.
enum Walked<T: Types> {
    /// It has the whole path, and holds this there.
    Has(Place<T>),
    /// It has not: what it names at the last point of the path that it has.
    RanOut(FieldSet),
}

impl<T: Types> Clone for Walked<T> {
    fn clone(&self) -> Self {
        match self {
            Walked::Has(place) => Walked::Has(place.clone()),
            Walked::RanOut(names) => Walked::RanOut(names.clone()),
        }
    }
}

impl<T: Types> TargetPath<T> {
    /// The path of no step.
    pub fn empty() -> TargetPath<T> {
        TargetPath { last: None, len: 0 }
    }

    /// How many steps it has.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it has no step.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// This path followed by a step.
    pub fn then(&self, step: TargetStep<T>) -> TargetPath<T> {
        TargetPath {
            last: Some(Rc::new(TargetPathNode {
                step,
                before: self.last.clone(),
                walked: RefCell::new(None),
            })),
            len: self.len + 1,
        }
    }

    /// This path without its last step; the empty path's is itself.
    pub fn before(&self) -> TargetPath<T> {
        match &self.last {
            Some(node) => TargetPath {
                last: node.before.clone(),
                len: self.len - 1,
            },
            None => TargetPath::empty(),
        }
    }

    /// The steps, from the index down.
    pub fn steps(&self) -> Vec<TargetStep<T>> {
        let mut steps = Vec::with_capacity(self.len);
        let mut here = &self.last;
        while let Some(node) = here {
            steps.push(node.step);
            here = &node.before;
        }
        steps.reverse();
        steps
    }
}

/// Freed by a loop: the drop glue that rustc writes would recurse once for each step of the path. A node that is freed takes
/// out what stands before it, and goes back along the path for as long as it is the last holder.
impl<T: Types> Drop for TargetPathNode<T> {
    fn drop(&mut self) {
        let mut here = self.before.take();
        while let Some(node) = here {
            here = match Rc::try_unwrap(node) {
                Ok(mut node) => node.before.take(),
                Err(_) => None,
            };
        }
    }
}

/// A step of a target place.
pub enum TargetStep<T: Types> {
    /// `(c', i)`: the i-th field of a constructor c', from 0.
    Con(T::Con, usize),
    /// `f`: a record's field.
    Field(T::Field),
}
copy_type!(TargetStep);

impl<T: Types> TargetPlace<T> {
    /// The place (k) of 5.2's q_k.
    pub fn index(index: usize) -> TargetPlace<T> {
        TargetPlace {
            index,
            path: TargetPath::empty(),
        }
    }

    /// A part's place: its parent's followed by the step (7.2, 7.7).
    pub fn then(&self, step: TargetStep<T>) -> TargetPlace<T> {
        TargetPlace {
            index: self.index,
            path: self.path.then(step),
        }
    }
}

/// What a target place holds and names, as declared ([`ConDecl::at_place`]).
pub struct Held<T: Types> {
    /// What it holds (3.6). `None`: the declared target does not have, along the path, the
    /// constructor that a step names; the place holds nothing, and is not bare.
    pub holds: Option<Place<T>>,
    /// The fields that the target names there (3.7), before any closure. Where the path runs past
    /// what the declared target has, what it names at the last point of the path that it has.
    pub names: FieldSet,
}

impl<T: Types> Held<T> {
    /// The field, or the component of a field, that a *bare* place holds (3.6).
    pub fn bare(&self) -> Option<(usize, &[T::Field])> {
        match &self.holds {
            Some(Place::Field(k, path)) => Some((*k, path)),
            _ => None,
        }
    }
}

impl<T: Types> ConDecl<T> {
    /// The declared target followed down a place's path (3.6, 19.5). At a record's field of
    /// something that is no record value it is the projection.
    pub fn at_place(&self, place: &TargetPlace<T>) -> Held<T> {
        // Back from the place's last step to the nearest one down to which the walk is kept, and forward again from there.
        let (mut ahead, mut back) = (Vec::new(), &place.path.last);
        let mut walked = loop {
            let Some(node) = back else {
                break Walked::Has(self.target[place.index].clone());
            };
            if let Some((con, walked)) = &*node.walked.borrow()
                && *con == self.con
            {
                break walked.clone();
            }
            ahead.push(node);
            back = &node.before;
        };
        for node in ahead.into_iter().rev() {
            walked = match walked {
                Walked::Has(here) => match Self::one_step_down(&here, node.step) {
                    Some(place) => Walked::Has(place),
                    None => Walked::RanOut(here.names()),
                },
                ran_out @ Walked::RanOut(_) => ran_out,
            };
            *node.walked.borrow_mut() = Some((self.con, walked.clone()));
        }
        match walked {
            Walked::Has(here) => Held {
                names: here.names(),
                holds: Some(here),
            },
            Walked::RanOut(names) => Held { holds: None, names },
        }
    }

    fn one_step_down(here: &Place<T>, step: TargetStep<T>) -> Option<Place<T>> {
        match (here, step) {
            (Place::Con(c, args), TargetStep::Con(named, i)) if *c == named => args.get(i).cloned(),
            (Place::Record(fields), TargetStep::Field(f)) => {
                fields.iter().find(|(g, _)| *g == f).map(|(_, p)| p.clone())
            }
            (Place::Field(k, path), TargetStep::Field(f)) => {
                let mut path = path.clone();
                path.push(f);
                Some(Place::Field(*k, path))
            }
            (Place::Other { names }, TargetStep::Field(_)) => Some(Place::Other {
                names: names.clone(),
            }),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// 3.5, 7.9: what is carried when it is read
// ---------------------------------------------------------------------------------------------

/// The substitutions that the steps of a path have put through its state, in their order (7.9). Each is shared
/// with every state that comes of the one that it was put through.
pub type Trail<T> = Vec<Rc<Rho<T>>>;

/// A value with its type that a state holds to be LOOKED UP, and that no rule reads at every step: a slot's
/// (3.5), and that of a row of a node's record. It is "carried through every later step" (3.5) when it is read:
/// it notes how many of the trail's substitutions it has been put through, and a reader puts the rest
/// through, in their order, by the same [`Sem::under`] that a step would have called. So a reader gets
/// what it would get if every step carried everything, and what nobody reads costs nothing. (Carried at every
/// step, the rows of the records alone cost the cube of a path's length in calls.)
///
/// The fields are private: there is no way to the value but [`Carried::read`] and [`Carried::brought_up`].
pub struct Carried<T: Types> {
    value: T::V,
    ty: Option<T::V>,
    through: u32,
}
copy_type!(Carried);

impl<T: Types> Carried<T> {
    /// `value`, and its type if it has one, as they stand after all of `trail`.
    pub fn new(value: T::V, ty: Option<T::V>, trail: &Trail<T>) -> Carried<T> {
        Carried {
            value,
            ty,
            through: trail.len() as u32,
        }
    }

    /// What is never carried: it is read as it stood.
    pub fn as_it_stood(value: T::V, ty: Option<T::V>) -> Carried<T> {
        Carried {
            value,
            ty,
            through: u32::MAX,
        }
    }

    /// The same, never to be carried from here on. It has just been made, so nothing is owed to it.
    pub fn kept_as_it_stands(self) -> Carried<T> {
        Carried::as_it_stood(self.value, self.ty)
    }

    /// The value and its type as they stand after all of `trail`. Nothing is kept: a caller that holds the state
    /// by a shared reference may stand in a scope that has assumed a face, and what is computed there is not to
    /// outlive that scope.
    pub fn read<S: Sem<T = T>>(
        &self,
        s: &mut S,
        trail: &[Rc<Rho<T>>],
    ) -> Ask<(T::V, Option<T::V>)> {
        // (Under an assumed face a substitution gives the value as that face restricts it. The three places that assume one read
        // nothing that is held so: [`crate::faces`]' check of a face, `lower::pi_over`, and [`State::check`].)
        if !self.is_owed_nothing(trail) {
            s.carries_late();
        }
        let (mut value, mut ty) = (self.value, self.ty);
        for rho in trail.iter().skip(self.through as usize) {
            value = s.under(value, rho)?;
            if let Some(ty) = &mut ty {
                *ty = s.under_type(*ty, rho)?;
            }
        }
        Ok((value, ty))
    }

    /// [`Carried::read`], and the result is kept. For a state that its holder owns: it goes down by value into
    /// whatever scope it is read in, so what is kept in it ends with that scope.
    pub fn brought_up<S: Sem<T = T>>(
        &mut self,
        s: &mut S,
        trail: &Trail<T>,
    ) -> Ask<(T::V, Option<T::V>)> {
        let (value, ty) = self.read(s, trail)?;
        let through = self.through.max(trail.len() as u32);
        *self = Carried { value, ty, through };
        Ok((value, ty))
    }

    /// The value and its type as they are held: for what is owed nothing. That is so of every slot of a label that
    /// [`Label::settled`] has made, and of a column's own slot, which every step brings up to date
    /// ([`State::through`]). In a label that a STOP is told with, something may be owed: after a stop nothing can be
    /// computed, and the words show the slot as it last stood.
    pub fn as_held(&self) -> (T::V, Option<T::V>) {
        (self.value, self.ty)
    }

    /// The value as it is held, with the substitutions that it is still owed, in their order. For a print, which is made when no [`Sem`] is at hand (20.7a).
    pub fn owed<'t>(&self, trail: &'t Trail<T>) -> (T::V, &'t [Rc<Rho<T>>]) {
        let through = (self.through as usize).min(trail.len());
        (self.value, &trail[through..])
    }

    /// How much of the trail had been laid when it was last brought up to date.
    pub fn made_after(&self) -> usize {
        self.through as usize
    }

    /// Whether all of `trail` has been put through it.
    pub fn is_owed_nothing(&self, trail: &[Rc<Rho<T>>]) -> bool {
        self.through as usize >= trail.len()
    }
}

// ---------------------------------------------------------------------------------------------
// 3.5: the label, slots, present values
// ---------------------------------------------------------------------------------------------

/// The label (3.5): the function's left-hand side as it stands, `f p̄`. It is a table of slots; the
/// columns are its roots, and a slot that a split, an opening or 4.7 has taken apart lists its
/// parts. A refusal takes a clone of it (18.2).
pub struct Label<T: Types> {
    /// Which form of text the match is (18.2, `Of.form`).
    pub form: Form,
    /// The argument positions, in order, implicit ones included (11.1: the columns).
    pub columns: Vec<Slot>,
    /// Every slot; a [`Slot`] is a position in this list.
    pub rows: Vec<SlotRow<T>>,
    /// What the steps so far have put through the state: what a slot's value, or a row of a node's record, is owed ([`Carried`]).
    /// It stands here because a label goes wherever those are read: into a refusal, and to a leaf's [`Nodes`].
    pub trail: Trail<T>,
    /// The binders of Δ, and some that have left it, in the order in which the term would bind them if no recursion bound an argument again (3.9, (v)). Empty until the first node.
    pub(crate) plain: Vec<T::Var>,
    /// Whether a recursion has bound an argument again.
    pub(crate) reached: bool,
}
clone_struct!(Label {
    form,
    columns,
    rows,
    trail,
    plain,
    reached
});

/// What a slot holds (3.5).
pub struct SlotRow<T: Types> {
    /// The present value, over Γ , Δ, of what stands there, and its type; a dimension has none.
    pub held: Carried<T>,
    /// The slot's own variable, while it is live: the slot is **direct** (4.2). `None`: the slot is
    /// **indirect**, because its variable has been solved, split or opened, or because 4.7 made
    /// the slot at a value. A variable that is bound again is still itself, under its new binder.
    pub own: Option<T::Var>,
    /// Whether the position is an implicit one.
    pub implicit: bool,
    /// The nested positions that 4.6, 4.7 or 8.1 has made of it.
    pub parts: Parts<T>,
}
clone_struct!(SlotRow {
    held,
    own,
    implicit,
    parts
});

/// The nested positions of a slot (3.5).
pub enum Parts<T: Types> {
    /// None: the slot is whole.
    Whole,
    /// A constructor's fields (4.6; 4.7, row 3), one slot for each declared field, then one for
    /// each dimension.
    Con(T::Con, Vec<Slot>),
    /// A record's components (8.1; 4.7, row 1), in the type's order.
    Tuple(Vec<Slot>, Labels<T>),
}

impl<T: Types> Parts<T> {
    /// Each part, with the step to it.
    pub fn steps(&self) -> impl DoubleEndedIterator<Item = (PatStep<T>, Slot)> + '_ {
        let slots = match self {
            Parts::Whole => &[][..],
            Parts::Con(_, slots) | Parts::Tuple(slots, _) => slots,
        };
        (slots.iter().enumerate()).map(move |(k, slot)| match self {
            Parts::Con(c, _) => (PatStep::Con(*c, k), *slot),
            Parts::Tuple(_, labels) => (labels.step(k), *slot),
            Parts::Whole => unreachable!("it has no part"),
        })
    }

    /// The part to which `step` leads.
    pub fn at(&self, step: PatStep<T>) -> Option<Slot> {
        match (self, step) {
            (Parts::Con(c, slots), PatStep::Con(d, k)) if *c == d => slots.get(k).copied(),
            (Parts::Tuple(slots, labels), _) => labels.part(slots, step).copied(),
            _ => None,
        }
    }
}

impl<T: Types> Clone for Parts<T> {
    fn clone(&self) -> Self {
        match self {
            Parts::Whole => Parts::Whole,
            Parts::Con(c, slots) => Parts::Con(*c, slots.clone()),
            Parts::Tuple(slots, labels) => Parts::Tuple(slots.clone(), labels.clone()),
        }
    }
}

impl<T: Types> Label<T> {
    /// An answer passes; a stop becomes the refusal, told with who asked and about what (19.7). The answer
    /// comes first among the arguments, as in [`settle`], so that `label.asked(s.sort(ty), s, …)`
    /// borrows `s` twice in turn and not at once.
    pub fn asked<S: Sem<T = T>, R>(
        &self,
        answer: Ask<R>,
        s: &mut S,
        by: Asked,
        about: &[Typed<T::V>],
        at: T::At,
    ) -> Result<R, FailedOf<S>> {
        settle(answer, s, || Asking::of(by, about.to_vec()), self, at)
    }

    /// A refusal, made where the premise fails (18.2). It holds the label with every slot's value as it now stands
    /// ([`Label::settled`]): whoever words it reads it when the scopes of the place have ended. A stop that is met on the
    /// way ends the match as a stop at a step would have ended it: it is told, and not the refusal.
    pub fn refused<S: Sem<T = T>>(&self, s: &mut S, why: Why<T>, at: T::At) -> FailedOf<S> {
        match self.settled(s) {
            Ok(label) => Failed::new(why, label, at, s.here()),
            Err(stop) => {
                let asking = Asking::of(Asked::new(Rule::Lowering, Premise::Carrying), Vec::new());
                finish(s, stop, asking, self.clone(), at)
            }
        }
    }

    /// The label with each slot's value and type as they now stand, and nothing owed.
    pub fn settled<S: Sem<T = T>>(&self, s: &mut S) -> Ask<Label<T>> {
        let mut label = self.clone();
        let trail = std::mem::take(&mut label.trail);
        for row in &mut label.rows {
            let (value, ty) = row.held.read(s, &trail)?;
            row.held = Carried::new(value, ty, &label.trail);
        }
        Ok(label)
    }

    /// A slot's value and type as they now stand. Nothing is kept ([`Carried::read`]).
    pub fn read<S: Sem<T = T>>(&self, s: &mut S, slot: Slot) -> Ask<(T::V, Option<T::V>)> {
        self.row(slot).held.read(s, &self.trail)
    }

    /// A slot's value and type as they now stand; they are kept ([`Carried::brought_up`]).
    pub fn brought_up<S: Sem<T = T>>(
        &mut self,
        s: &mut S,
        slot: Slot,
    ) -> Ask<(T::V, Option<T::V>)> {
        self.rows[slot.0 as usize].held.brought_up(s, &self.trail)
    }

    /// `value`, and its type if it has one, which stand as they now are, to be held.
    pub fn held_from_now(&self, value: T::V, ty: Option<T::V>) -> Carried<T> {
        Carried::new(value, ty, &self.trail)
    }

    /// About how many bytes a copy of it holds.
    fn weight(&self) -> usize {
        size_of::<Label<T>>()
            + size_of::<SlotRow<T>>() * self.rows.len()
            + size_of::<Slot>() * self.columns.len()
            + size_of::<Rc<Rho<T>>>() * self.trail.len()
            + size_of::<T::Var>() * self.plain.len()
    }

    /// A copy, counted ([`Sem::holds`]).
    pub fn copied<S: Sem<T = T>>(&self, s: &mut S) -> Label<T> {
        s.holds(self.weight());
        self.clone()
    }

    /// The label with no column.
    pub fn empty(form: Form) -> Label<T> {
        Label {
            form,
            columns: Vec::new(),
            rows: Vec::new(),
            trail: Vec::new(),
            plain: Vec::new(),
            reached: false,
        }
    }

    /// The plain order (3.9, (v)); empty where it is the order in which the term does bind.
    pub fn plain_order(&self) -> &[T::Var] {
        if self.reached { &self.plain } else { &[] }
    }

    /// In [`Label::plain`], `these` come before `x`: those that stood after it, in that order, and then those that are new.
    pub(crate) fn put_before(&mut self, x: T::Var, these: &[T::Var]) {
        let Some(at) = self.plain.iter().position(|y| *y == x) else {
            return;
        };
        let new = Vec::from_iter(these.iter().filter(|y| !self.plain.contains(y)).copied());
        let (ahead, rest): (Vec<_>, Vec<_>) =
            (self.plain.drain(at..)).partition(|y| these.contains(y));
        self.plain.extend([ahead, new, rest].concat());
    }

    /// In [`Label::plain`], `x` has the binder `new`.
    pub(crate) fn is_bound_again(&mut self, x: T::Var, new: T::Var) {
        (self.plain.iter_mut().filter(|y| **y == x)).for_each(|y| *y = new);
    }

    /// A new slot. It is no column and no part until it is listed as one.
    pub fn add(&mut self, row: SlotRow<T>) -> Slot {
        self.rows.push(row);
        Slot((self.rows.len() - 1) as u32)
    }

    /// A new slot that nothing has taken apart, at a value and a type that stand as they now are.
    pub fn add_whole(
        &mut self,
        value: T::V,
        ty: Option<T::V>,
        own: Option<T::Var>,
        implicit: bool,
    ) -> Slot {
        let held = self.held_from_now(value, ty);
        self.add(SlotRow {
            held,
            own,
            implicit,
            parts: Parts::Whole,
        })
    }

    /// What a slot holds.
    pub fn row(&self, slot: Slot) -> &SlotRow<T> {
        &self.rows[slot.0 as usize]
    }

    /// What a slot holds, to change it.
    pub fn row_mut(&mut self, slot: Slot) -> &mut SlotRow<T> {
        &mut self.rows[slot.0 as usize]
    }

    /// The slot whose own variable is `x`.
    pub fn slot_of(&self, x: T::Var) -> Option<Slot> {
        self.rows
            .iter()
            .position(|row| row.own == Some(x))
            .map(|k| Slot(k as u32))
    }

    /// Every slot in the order of columns (4.2): by the argument that it descends from, then depth
    /// first, left to right. A slot comes before its parts.
    pub fn in_order(&self) -> Vec<Slot> {
        let mut order = Vec::with_capacity(self.rows.len());
        let mut todo: Vec<Slot> = self.columns.iter().rev().copied().collect();
        while let Some(slot) = todo.pop() {
            order.push(slot);
            match &self.row(slot).parts {
                Parts::Whole => {}
                Parts::Con(_, parts) | Parts::Tuple(parts, _) => {
                    todo.extend(parts.iter().rev().copied());
                }
            }
        }
        order
    }
}

/// The handle that a leaf gives the elaborator, and the elaborator gives back to
/// [`crate::rec::serve`] (19.8): the nodes above the leaf, from the root down, each with its telescope's
/// present values (3.5), and the label at the leaf, for a call's refusal (18.2). Made by
/// [`State::handle`].
pub struct Nodes<T: Types> {
    /// The records; a [`NodeId`] is a position in this list.
    pub list: Vec<Rc<NodeRecord<T>>>,
    /// The label at the leaf.
    pub label: Label<T>,
}
clone_struct!(Nodes { list, label });

/// What the state records at a split, an opening or a recursion node (3.5): "that node's telescope
/// and the label as it then stood", with each entry's present value, "carried through every later
/// step as a slot's is".
pub struct NodeRecord<T: Types> {
    /// What the node is.
    pub kind: NodeKind<T>,
    /// The text on whose account it stands: the first pattern, or the first call, that asked for it.
    pub at: T::At,
    /// The node's telescope, in Δ's order at the node; then, in a case, what the case has bound.
    pub telescope: Vec<Present<T>>,
    /// The columns' values **as the label then stood**, over the node's telescope as it then was:
    /// 11.8's p̄. These are not carried: 11.8, 3 puts θ through them, which replaces every variable
    /// of that telescope. So they are among the few things in a state that may name what has left Δ.
    pub columns: Vec<ColumnThen<T>>,
}
clone_struct!(NodeRecord {
    kind,
    at,
    telescope,
    columns
});

/// A column's value as the label stood at a node.
pub struct ColumnThen<T: Types> {
    /// The value.
    pub value: T::V,
    /// Its type; a dimension has none, and is compared by [`Sem::dims_equal`].
    pub ty: Option<T::V>,
}
copy_type!(ColumnThen);

/// What a node is (4.3).
pub enum NodeKind<T: Types> {
    /// A split (5.1), an absurd one among them (4.8).
    Split,
    /// An opening (8.1); with its fields, if a record's pattern has asked for it at a declared record (5.4).
    Opening(Option<Rc<Fields<T>>>),
    /// `ind y` (11.6): it is a split too.
    Ind(Recursion<T>),
    /// `rec y` (11.7).
    Rec(Recursion<T>),
}

impl<T: Types> Clone for NodeKind<T> {
    fn clone(&self) -> Self {
        match self {
            NodeKind::Split => NodeKind::Split,
            NodeKind::Opening(fields) => NodeKind::Opening(fields.clone()),
            NodeKind::Ind(r) => NodeKind::Ind(r.clone()),
            NodeKind::Rec(r) => NodeKind::Rec(r.clone()),
        }
    }
}

/// The fields of a declared record that a record's pattern has opened (5.4).
pub struct Fields<T: Types> {
    /// The record's place.
    pub place: PatPlace<T>,
    /// Its slot, whose parts are the fields'.
    pub slot: Slot,
    /// By field.
    pub rest_on: Vec<FieldRests>,
}

/// What a recursion node keeps for its calls (11.3, 11.8).
pub struct Recursion<T: Types> {
    /// X.
    pub sort: T::Sort,
    /// y's place: where the calls that it serves descend.
    pub place: PatPlace<T>,
    /// The calls that 11.3 gave it, each with what only the search knew of it.
    pub serves: Vec<Served<T>>,
    /// ē **as it stood at the node**, over the node's telescope as it then was. Like
    /// [`NodeRecord::columns`] it is not carried: 11.8, 5's `ē[ρ ≔ s̄]` is `ē[θ]`, by [`Present::was`].
    pub indices: Vec<Typed<T::V>>,
    /// G **as it stood at the node**; never carried: 11.8, 4 puts θ through it. The served term is stated
    /// at `Π Δᵍ. G[θ]`, where the motive binds Δᵍ's dimensions as lines (15.4).
    pub goal: T::V,
    /// At a node of a block of functions (11.9): the block's members. Nothing at a lone function's
    /// node. It is never carried: [`State::through`] leaves it alone.
    pub block: Option<Rc<Vec<Member<T>>>>,
    /// The entries of the reach that ē names (11.5, "By the indices", steps 2 to 4), by the binders that they had at the
    /// node. 11.8, 5's `refl`s hold what a call has at such an entry to the part's own index: the call has no choice there.
    /// A datum of the derivation, read by [`crate::rec::takes_by_the_calls_choice`] alone. (At a node of a block these are binders of the function
    /// in whose tree the node stands. A call of another member goes by that member's own telescope, of whose indices nothing
    /// is kept: there nothing is exempt.)
    pub pinned: Vec<T::Var>,
    /// [`State::solved_places`], at the node.
    pub solved: Vec<PatPlace<T>>,
}
clone_struct!(Recursion {
    sort,
    place,
    serves,
    indices,
    goal,
    block,
    pinned,
    solved
});

/// A member of a block of functions, as a node of the block keeps it for its calls (11.9, 11.8).
pub struct Member<T: Types> {
    /// The data type of its recursion variable.
    pub sort: T::Sort,
    /// The place of its recursion variable.
    pub place: PatPlace<T>,
    /// The member's root telescope as it stood; never carried.
    pub telescope: Vec<Present<T>>,
    /// Its columns' values as its label stood at the root.
    pub columns: Vec<ColumnThen<T>>,
    /// ē of its recursion variable's type, as it stood.
    pub indices: Vec<Typed<T::V>>,
    /// Its goal, as it stood at the root ([`Recursion::goal`]).
    pub goal: T::V,
    /// j: which component of its sort's motive it is; nothing where its sort has one member.
    pub component: Option<usize>,
}
clone_struct!(Member {
    sort,
    place,
    telescope,
    columns,
    indices,
    goal,
    component
});

/// A call that a node serves (11.3, 4), with what 11.8 needs and only the search, which compared the
/// call's text with its clause's patterns, could tell.
pub struct Served<T: Types> {
    /// The call.
    pub call: CallId,
    /// Which member of the block is called (11.9); 0 at a lone function.
    pub of: usize,
    /// The steps from y's place down to the part at which the call descends (11.8, 1).
    pub steps: Vec<Down<T>>,
    /// How many arguments t̄ the part `z t̄` of an infinitary field is applied to; else none.
    pub applied: usize,
    /// The columns of Σ at which the call repeats: `CallsEquationFails`'s `to_write_out`.
    pub repeats: Vec<u32>,
}
clone_struct!(Served {
    call,
    of,
    steps,
    applied,
    repeats
});

/// `call`'s entry among the calls that a node serves, which stand in the order of their numbers: whoever makes such a list
/// sorts it ([`crate::rec`]). By bisection: every call of a body asks, at the leaf and when it is served, and a search from
/// the front for each costs the square of their number, which no step counts.
pub fn served_among<T: Types>(serves: &[Served<T>], call: CallId) -> Option<&Served<T>> {
    let k = serves.binary_search_by_key(&call, |served| served.call);
    k.ok().map(|k| &serves[k])
}

/// A step `c.k` down to a part (11.8, 1).
pub struct Down<T: Types> {
    /// c.
    pub con: T::Con,
    /// k: the field's declared position.
    pub field: usize,
    /// i: it is c's i-th recursive field, from 0.
    pub nth: usize,
}
copy_type!(Down);

impl<T: Types> NodeRecord<T> {
    /// About how many bytes it holds ([`Sem::holds`]).
    pub fn weight(&self) -> usize {
        size_of::<NodeRecord<T>>()
            + size_of::<Present<T>>() * self.telescope.len()
            + size_of::<ColumnThen<T>>() * self.columns.len()
    }
}

/// An entry of a node's telescope with its present value (3.5, 11.8).
pub struct Present<T: Types> {
    /// The binder that the entry had at the node: what θ replaces (11.8, 3).
    pub was: T::Var,
    /// For a dimension, the key of its cube as it stood at the node (the cube's first dimension): P
    /// binds each cube by one `ext`, so a served call applies the hypothesis to all the dimensions of
    /// one cube at once, by one `ext_app` (11.8). Nothing for a variable.
    pub cube: Option<T::Var>,
    /// Its type as it stood at the node, NOT carried: 11.8, 5 asks an argument with no place to have
    /// "the type that P gives it there", which is this under θ. A dimension has none.
    pub was_ty: Option<T::V>,
    /// Which part of the node's telescope it is.
    pub part: Part,
    /// The pattern place at which it stood, if at one.
    pub place: Option<PatPlace<T>>,
    /// What the steps since have made of it: "a split puts `c Δc` for it, a solution its solution,
    /// a binding again the new variable" (11.8); and the present type, of which a dimension has none.
    pub held: Carried<T>,
}
clone_struct!(Present {
    was,
    cube,
    was_ty,
    part,
    place,
    held
});

/// Which part of a node's telescope an entry is (5.1, 11.5 to 11.7).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// Before the variable in hand and before the reach: left in place.
    Before,
    /// Of the reach Σ: bound again, as a copy.
    Reach,
    /// The variable in hand: x, or y.
    InHand,
    /// After the variable in hand, and movable: bound again.
    After,
    /// After the variable in hand, and it stays.
    Stays,
    /// Of Δᵍ (15.4): after the variable in hand and bound again like the rest, but a call's d̄ stops
    /// before it (11.8, 4).
    BroughtIn,
    /// An index variable ȳₖ of a `rec` node.
    Index(usize),
    /// An equation that the node put, by its index position.
    Equation(usize),
    /// A field of the case, by its declared position.
    Field(usize),
    /// The hypothesis of that field.
    Hypothesis(usize),
    /// H.
    Below,
    /// A component, by its position among the record's fields.
    Component(usize),
}

// ---------------------------------------------------------------------------------------------
// 3.7: fields and the block
// ---------------------------------------------------------------------------------------------

/// The case whose equations are being taken (5.2, 3.7). It stands in the state from the case's
/// start until no equation of it is left; beneath, its fields "are variables like any other".
pub struct CaseInHand<T: Types> {
    /// The split.
    pub node: NodeId,
    /// X's declaration.
    pub declared: Rc<Declared<T>>,
    /// c's position in it.
    pub con: usize,
    /// What has become of each declared field.
    pub fields: Vec<FieldNow<T>>,
    /// The cubes that stood before the place where x stood, each by its key: under this case's
    /// equations they stay (3.4, 3).
    pub cubes_before: Vec<T::Var>,
    /// The split's span.
    pub at: T::At,
}
clone_struct!(CaseInHand {
    node,
    declared,
    con,
    fields,
    cubes_before,
    at
});

/// What has become of a field of the case in hand (3.7).
pub enum FieldNow<T: Types> {
    /// Unsolved: a live variable.
    Unsolved(T::Var),
    /// Opened (8.2): it counts as its components.
    Opened(Kids<(T::Field, FieldNow<T>)>),
    /// Solved by 7.5 or 7.6: it has left Δ.
    Solved,
    /// Unsolved, and held by a bare place whose equation One element discharged (7.1): it is a live
    /// variable, and is out of later blocks.
    Spared(T::Var),
}

impl<T: Types> Clone for FieldNow<T> {
    fn clone(&self) -> Self {
        match self {
            FieldNow::Unsolved(x) => FieldNow::Unsolved(*x),
            FieldNow::Opened(parts) => FieldNow::Opened(parts.clone()),
            FieldNow::Solved => FieldNow::Solved,
            FieldNow::Spared(x) => FieldNow::Spared(*x),
        }
    }
}

/// Each goes down by a loop: record types nest in a field's type as deep as the declarations make them
/// ([`Kids`]).
impl<T: Types> FieldNow<T> {
    /// Whether `x` is this field, or one of its components.
    pub fn holds(&self, x: T::Var) -> bool {
        let mut todo = vec![self];
        while let Some(field) = todo.pop() {
            match field {
                FieldNow::Unsolved(y) | FieldNow::Spared(y) if *y == x => return true,
                FieldNow::Opened(parts) => todo.extend(parts.iter().map(|(_, part)| part)),
                FieldNow::Unsolved(_) | FieldNow::Spared(_) | FieldNow::Solved => {}
            }
        }
        false
    }

    /// How far a path of components leads into the field: the last point reached, and the path that
    /// remains. `(Unsolved(x), rest)` with a path left is an unsolved component of x that nobody has
    /// opened yet, which is the normal case at Field's guard (7.5: "nothing is opened before the two
    /// cases have said who is solved"); `(Solved, _)` is solved.
    pub fn reach<'a, 'p>(&'a self, path: &'p [T::Field]) -> (&'a FieldNow<T>, &'p [T::Field]) {
        let (mut here, mut path) = (self, path);
        while let (FieldNow::Opened(parts), Some((first, rest))) = (here, path.split_first())
            && let Some((_, part)) = parts.iter().find(|(f, _)| f == first)
        {
            (here, path) = (part, rest);
        }
        (here, path)
    }

    /// [`FieldNow::reach`], to change what is reached: 8.2 sets [`FieldNow::Opened`] there.
    pub fn reach_mut<'a, 'p>(
        &'a mut self,
        path: &'p [T::Field],
    ) -> (&'a mut FieldNow<T>, &'p [T::Field]) {
        let (mut here, mut path) = (self, path);
        loop {
            let next = match (&*here, path.split_first()) {
                (FieldNow::Opened(parts), Some((first, _))) => {
                    parts.iter().position(|(f, _)| f == first)
                }
                _ => None,
            };
            match (here, next) {
                (FieldNow::Opened(parts), Some(k)) => {
                    here = &mut parts.make_mut()[k].1;
                    path = &path[1..];
                }
                (here, _) => return (here, path),
            }
        }
    }

    /// Pushes the variable of each unsolved component onto `out`, in the components' order.
    fn unsolved_into(&self, out: &mut Vec<T::Var>) {
        let mut todo = vec![self];
        while let Some(field) = todo.pop() {
            match field {
                FieldNow::Unsolved(x) => out.push(*x),
                FieldNow::Opened(parts) => todo.extend(parts.iter().rev().map(|(_, part)| part)),
                FieldNow::Solved | FieldNow::Spared(_) => {}
            }
        }
    }

    /// Applies `f` to each unsolved or spared component of the field, in the components' order.
    pub(crate) fn for_each_var(&mut self, f: &mut impl FnMut(&mut FieldNow<T>)) {
        let mut todo = vec![self];
        while let Some(field) = todo.pop() {
            match field {
                FieldNow::Opened(parts) => {
                    todo.extend(parts.make_mut().iter_mut().rev().map(|(_, part)| part));
                }
                FieldNow::Solved => {}
                live => f(live),
            }
        }
    }

    fn let_go(&mut self, todo: &mut Vec<FieldNow<T>>) {
        if let FieldNow::Opened(parts) = self {
            let mut named = Vec::new();
            parts.let_go(&mut named);
            todo.extend(named.into_iter().map(|p| p.1));
        }
    }
}

/// Freed by a loop ([`Kids`]).
impl<T: Types> Drop for FieldNow<T> {
    fn drop(&mut self) {
        if !matches!(self, FieldNow::Opened(_)) {
            return;
        }
        let mut todo = Vec::new();
        self.let_go(&mut todo);
        while let Some(mut field) = todo.pop() {
            field.let_go(&mut todo);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// 3.1: the state
// ---------------------------------------------------------------------------------------------

/// `Γ ; Δ ⊢ G`, with a label (3.1).
pub struct State<T: Types> {
    /// Δ, in the order in which the emitted term binds (3.9, (iv)).
    pub delta: Vec<Entry<T>>,
    /// G, the goal: a type over Γ , Δ.
    pub goal: T::V,
    /// The label and its slots (3.5).
    pub label: Label<T>,
    /// The nodes above, from the root down, with their entries' present values (3.5). A [`NodeId`] is
    /// a position in this list. A record is shared with the states that come of this one: no step writes to it
    /// ([`Carried`]), and a case that adds its own rows to its node's record gets a copy of that one.
    pub nodes: Vec<Rc<NodeRecord<T>>>,
    /// The case whose equations are being taken, if one is (3.7).
    pub case: Option<CaseInHand<T>>,
    /// What has left Δ, and the old binder of each entry that was bound again (9.8): what no value
    /// in the state may name (3.9, (ii)). It is read by the debug check alone, and is kept in a debug
    /// build alone.
    pub gone: Segment<T>,
    /// **In the statement of a clause alone** ([`State::nothing_leaves`]): the binders of Λ that are dead
    /// (13.2), a cube's every dimension. There `delta` is all of Λ, live and dead, in Λ's order, with the
    /// equations of the pattern in hand at its end: a solved, split or opened binder keeps its place
    /// and its type and is listed here, and so is the old binder of each entry that got a copy (13.4, 5).
    /// Empty in every other form.
    pub dead: Vec<T::Var>,
    /// The sorts that [`State::initial`] asked at this match's root; none in a state that it did not make.
    pub root: Option<Rc<RootSorts<T>>>,
    /// In the state at the root of a function by clauses alone, and there only until the root's node is made: the cell in
    /// which a split that is that node says from which position of the root's telescope on it has bound the entries
    /// itself, beneath the `let` of its eliminator (9.4; [`crate::lower::split_at_the_root`]).
    pub root_bound_from: Option<Rc<Cell<usize>>>,
    /// In the state beneath a `rec` node's step alone, and there only until the next node is made.
    pub step_names: Option<InAStep<T>>,
    /// Beneath a case of an `ind` node whose variable stands behind a cube, if the case has hypotheses (14.4 (a)): that variable, and the node's span.
    pub calls_behind: Option<(WhyEntry<T>, T::At)>,
}

/// What becomes of the eliminator of the first split beneath a `rec` node's step (9.8a).
pub enum InAStep<T: Types> {
    /// If the split is of this variable, y', the eliminator is left in the cell, to be bound above the step's λs.
    Above(T::Var, Rc<RefCell<Option<Named<T>>>>),
    /// At an indexed family it names ȳ. It is admitted once, over what the split does not bind again.
    AdmittedOnce,
}

impl<T: Types> Clone for InAStep<T> {
    fn clone(&self) -> Self {
        match self {
            InAStep::Above(y, named) => InAStep::Above(*y, named.clone()),
            InAStep::AdmittedOnce => InAStep::AdmittedOnce,
        }
    }
}

/// An eliminator that a term names by the variable `e`, with what [`Sem::let_eliminator`] wants to bind it.
pub struct Named<T: Types> {
    /// The variable.
    pub e: T::Var,
    /// Its type.
    pub ty: T::Tm,
    /// The eliminator's levels, parameters and motive.
    pub head: crate::sem::ElimHead<T>,
    /// Its methods.
    pub methods: Vec<T::Tm>,
}

/// The sorts that 3.8 asks at a match's root, in the order in which it asks them. The statement of each clause starts from
/// the same declared type by the same rule (13.3, 1), so they serve it too ([`State::initial_knowing`]): the rule is run
/// again, on binders of its own, and these questions are not asked again.
pub struct RootSorts<T: Types> {
    /// Of the type of each variable that was brought into Δ.
    pub entries: Vec<SortOf<T::Lv>>,
    /// Of the goal, each time that the rider asked (15.4). The last is the sort of the root's goal, and of every goal that
    /// comes of it by substitution: no substitution changes a sort (15.1).
    pub goals: Vec<SortOf<T::Lv>>,
}
clone_struct!(State {
    delta,
    goal,
    label,
    nodes,
    case,
    gone,
    dead,
    root,
    root_bound_from,
    step_names,
    calls_behind
});

/// As what a binder of the goal's Π is brought into Δ ([`State::bring_in`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Brought {
    /// A binder that the clauses' patterns fill: it gets a slot, and is a column (3.8, 11.1).
    Column {
        /// Whether it is written `{x : A}`.
        implicit: bool,
    },
    /// A `[φ]` binder of the declared telescope: never written in a pattern, so no column.
    Constraint,
    /// Of Δᵍ: 3.8's rider brought it in from a pretype goal (15.4). No pattern, no slot.
    ByTheRider,
}

/// How an entry after the variable in hand stands to it (3.4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    /// It is neither copied (6.1) nor bound again (9.3).
    Stays,
    /// The rule in hand binds it again, unless the step leaves it out (6.3).
    Movable,
}

/// What [`State::bind_again`] did: Ξ as it stood, and as it stands.
pub struct BoundAgain<T: Types> {
    /// Ξ as it stood before the step, in order: what the step's term is applied to, and what its
    /// motive is stated over (7.0).
    pub old: Vec<Entry<T>>,
    /// Ξ as it stands after the step, entry for entry, under its new binders: what `λ Ξ. rest`
    /// binds.
    pub new: Vec<Entry<T>>,
    /// The step's whole substitution: what the caller put, and each old binder of Ξ to its new one.
    pub rho: Rc<Rho<T>>,
}

impl<T: Types> State<T> {
    /// Whether this is the state of a clause's statement, Λ (section 13): nothing leaves it, and
    /// [`State::bind_again`] appends copies where a tree's state binds again (13.4). It is a fact of the state's own
    /// making, and no answer.
    pub fn nothing_leaves(&self) -> bool {
        self.label.form == Form::Statement
    }

    /// Whether `x` is a dead binder of Λ ([`State::dead`]).
    pub fn is_dead(&self, x: T::Var) -> bool {
        self.dead.contains(&x)
    }

    /// The position in Δ of the entry that binds `x`. `None`: x is not live (3.4); in a statement a dead
    /// binder stands in `delta` still, and is not live.
    pub fn position(&self, x: T::Var) -> Option<usize> {
        if self.is_dead(x) {
            return None;
        }
        self.delta.iter().position(|e| e.binds(x))
    }

    /// The live variable `x`.
    pub fn variable(&self, x: T::Var) -> Option<&Variable<T>> {
        self.delta
            .iter()
            .filter_map(Entry::as_variable)
            .find(|v| v.bound.var == x && !self.is_dead(x))
    }

    /// The equation in hand: the first one in Δ (7.0).
    pub fn equation_in_hand(&self) -> Option<EquationAt<T>> {
        self.delta
            .iter()
            .filter_map(Entry::as_variable)
            .find_map(|v| match &v.role {
                Role::Equation(e) => Some(EquationAt {
                    q: v.bound,
                    equation: (**e).clone(),
                }),
                _ => None,
            })
    }

    /// Whether the entry at position `i` stays or is movable (3.4's three clauses). It is a matter
    /// of sorts and positions, and of the case in hand; nothing is asked.
    pub fn standing(&self, i: usize) -> Standing {
        let stays = match &self.delta[i] {
            // 1: a variable at a pretype.
            Entry::Variable(v) => v.sort.is_pretype(),
            Entry::Cube(c) => {
                // 2: a cube with no face, if an entry at a pretype stands after it (15.3).
                let kept_by_the_rider = c.faces.is_empty()
                    && self.delta[i + 1..]
                        .iter()
                        .filter_map(Entry::as_variable)
                        .any(|v| v.sort.is_pretype());
                // 3: under the equations of a split of x, a cube that stood before x.
                let before_the_split = self
                    .case
                    .as_ref()
                    .is_some_and(|case| case.cubes_before.contains(&c.dims[0].0));
                kept_by_the_rider || before_the_split
            }
        };
        if stays {
            Standing::Stays
        } else {
            Standing::Movable
        }
    }

    /// The variables after position `in_hand` that stay: those of whose types 15.2's premise is
    /// asked. (A cube that stays has no type, and nothing is asked of it: 3.4.)
    pub fn variables_that_stay_after(&self, in_hand: usize) -> Vec<Bound<T>> {
        (in_hand + 1..self.delta.len())
            .filter(|&i| self.standing(i) == Standing::Stays)
            .filter_map(|i| self.delta[i].as_variable().map(|v| v.bound))
            .collect()
    }

    /// Ξ (7.0): every movable entry after position `in_hand`, in order, by its key, less those
    /// listed in `left_out` (6.3; 7.9 leaves q out too).
    pub fn movable_after(&self, in_hand: usize, left_out: &[T::Var]) -> Vec<T::Var> {
        (in_hand + 1..self.delta.len())
            .filter(|&i| self.standing(i) == Standing::Movable)
            .map(|i| self.delta[i].key())
            .filter(|key| !left_out.contains(key))
            .collect()
    }

    /// The wall (14.4 (b)): the first cube with a face that stands between two positions.
    pub fn wall_between(&self, from: usize, to: usize) -> Option<&Cube<T>> {
        let (low, high) = if from <= to { (from, to) } else { (to, from) };
        self.delta[low..high]
            .iter()
            .filter_map(Entry::as_cube)
            .find(|c| !c.faces.is_empty())
    }

    /// The listed entries, in Δ's order, as a [`Segment`].
    pub fn segment(&self, keys: &[T::Var]) -> Segment<T> {
        let entries = self
            .delta
            .iter()
            .filter(|e| keys.contains(&e.key()))
            .map(Entry::in_a_segment)
            .collect();
        Segment { entries }
    }

    /// The block of an equation (3.7), in Δ's order: the fields that c's declared target names at
    /// the equation's place, closed under the fields that their declared types name; then less the
    /// fields that are solved, and less a field that One element has left unsolved. A field that
    /// has been opened counts as its unsolved components, less, where `solving` is one of them,
    /// all of that field's. An equation with no place, or of no case in hand, has an empty block.
    pub fn block(&self, equation: &Equation<T>, solving: Option<T::Var>) -> Vec<T::Var> {
        let (Some(case), Some(place)) = (&self.case, &equation.place) else {
            return Vec::new();
        };
        if case.node != equation.put_by {
            return Vec::new();
        }
        let decl = &case.declared.cons[case.con];
        let named = decl.at_place(place).names.closed_under(&decl.fields);
        let mut block = Vec::new();
        for k in named.iter() {
            let field = &case.fields[k];
            if !solving.is_some_and(|w| field.holds(w)) {
                field.unsolved_into(&mut block);
            }
        }
        block.sort_by_key(|x| self.position(*x));
        block
    }

    /// A copy, counted ([`Sem::holds`]): for a case, or to be held to the faces when the subtree has been compiled.
    pub fn copied<S: Sem<T = T>>(&self, s: &mut S) -> State<T> {
        let own = size_of::<State<T>>()
            + size_of::<Entry<T>>() * self.delta.len()
            + size_of::<Rc<NodeRecord<T>>>() * self.nodes.len();
        s.holds(own + self.label.weight());
        self.clone()
    }

    /// Records a node (3.5), and gives its number.
    pub fn record_node(&mut self, record: NodeRecord<T>) -> NodeId {
        self.nodes.push(Rc::new(record));
        NodeId((self.nodes.len() - 1) as u32)
    }

    /// Δ's live binders, in Δ's order: a variable's, an equation's, each dimension of a cube
    /// ([`crate::sem::Leaf::live`]).
    pub fn live(&self) -> Vec<T::Var> {
        let mut out = Vec::new();
        for entry in self.delta.iter().filter(|e| !self.is_dead(e.key())) {
            match entry {
                Entry::Cube(c) => out.extend(c.dims.iter().map(|d| d.0)),
                other => out.push(other.key()),
            }
        }
        out
    }

    /// The pattern place of each live binder that stands at one (11.1), in Δ's order: for a refusal's words
    /// ([`Failed::placed`]).
    pub fn places(&self) -> Vec<(T::Var, PatPlace<T>)> {
        let mut out = Vec::new();
        for entry in self.delta.iter().filter(|e| !self.is_dead(e.key())) {
            match entry {
                Entry::Variable(v) => out.extend(v.place.clone().map(|place| (v.bound.var, place))),
                Entry::Cube(c) => out.extend(
                    (c.dims.iter().zip(&c.places))
                        .filter_map(|(d, place)| Some((d.0, place.clone()?))),
                ),
            }
        }
        out
    }

    /// Those of [`State::live`] that are a hypothesis of an `ind` node or a `Below` argument of a `rec` node
    /// ([`crate::sem::Leaf::left_out`]).
    pub fn left_out(&self) -> Vec<T::Var> {
        (self.delta.iter())
            .filter_map(Entry::as_variable)
            .filter(|v| matches!(v.role, Role::Hypothesis { .. } | Role::Below { .. }))
            .map(|v| v.bound.var)
            .collect()
    }

    /// Δ's entries that are the proof of an index equation (3.6), each with its type: for a refusal's words
    /// ([`Failed::with_equations`]).
    pub fn equations(&self) -> Vec<(T::Var, T::V)> {
        (self.delta.iter())
            .filter_map(Entry::as_variable)
            .filter(|v| matches!(v.role, Role::Equation(_)))
            .map(|v| (v.bound.var, v.bound.ty))
            .collect()
    }

    /// [`State::left_out`], each with what it is a hypothesis of: for a refusal's words ([`Failed::with_hypotheses`]).
    pub fn hypotheses(&self) -> Vec<Hypothesis<T>> {
        (self.delta.iter())
            .filter_map(Entry::as_variable)
            .filter_map(|v| match v.role {
                Role::Hypothesis { node, field } => {
                    let of_the_field = |p: &&Present<T>| p.part == Part::Field(field);
                    let place = (self.node(node).telescope.iter())
                        .find(of_the_field)
                        .and_then(|p| p.place.clone());
                    Some((v.bound.var, HypothesisOf::Field(place)))
                }
                Role::Below { .. } => Some((v.bound.var, HypothesisOf::Below)),
                _ => None,
            })
            .collect()
    }

    /// The handle on the nodes above, for a leaf (19.8).
    pub fn handle<S: Sem<T = T>>(&self, s: &mut S) -> Nodes<T> {
        Nodes {
            list: self.nodes.clone(),
            label: self.label.copied(s),
        }
    }

    /// The columns' values as the label stands, for [`NodeRecord::columns`].
    pub fn columns_now(&self) -> Vec<ColumnThen<T>> {
        self.label
            .columns
            .iter()
            .map(|&slot| {
                let held = &self.label.row(slot).held;
                debug_assert!(
                    held.is_owed_nothing(&self.label.trail),
                    "every step brings the columns' own slots up to date"
                );
                let (value, ty) = held.as_held();
                ColumnThen { value, ty }
            })
            .collect()
    }

    /// The places at which the label holds neither a constructor or tuple of its parts nor an entry that stands at that place: a
    /// solution, as a rule. Such a value can name any entry (11.8).
    pub fn solved_places(&self) -> Vec<PatPlace<T>> {
        let stands_at = |x: T::Var, place: &PatPlace<T>| {
            let its = self.delta.iter().find_map(|entry| match entry {
                Entry::Variable(v) => (v.bound.var == x).then_some(&v.place),
                Entry::Cube(c) => Some(&c.places[c.dims.iter().position(|dim| dim.0 == x)?]),
            });
            matches!(its, Some(Some(its)) if crate::rec::same_place(its, place))
        };
        let columns = self.label.columns.iter().enumerate();
        let mut todo: Vec<_> = (columns.map(|(j, slot)| (PatPlace::column(j), *slot))).collect();
        let mut solved = Vec::new();
        while let Some((place, slot)) = todo.pop() {
            let row = self.label.row(slot);
            match (row.own, &row.parts) {
                (Some(x), _) if stands_at(x, &place) => {}
                (Some(_), _) | (None, Parts::Whole) => solved.push(place),
                (None, parts) => todo.extend(parts.steps().map(|(step, p)| (place.then(step), p))),
            }
        }
        solved
    }

    /// The listed entries, in Δ's order, as they stand: a split's [`crate::deriv::Frame::xi`].
    pub fn entries(&self, keys: &[T::Var]) -> Vec<Entry<T>> {
        self.delta
            .iter()
            .filter(|e| keys.contains(&e.key()))
            .cloned()
            .collect()
    }

    /// The live copies of a node's reach, Σ°, in Δ's order, a component of an opened copy among them
    /// (3.7): what 6.3 leaves out at Field in the node's own case, and at Binder on a `rec` node's ȳₖ.
    pub fn copies_of(&self, node: NodeId) -> Vec<T::Var> {
        self.delta
            .iter()
            .filter_map(Entry::as_variable)
            .filter(|v| matches!(v.role, Role::Copy { node: of } if of == node))
            .map(|v| v.bound.var)
            .collect()
    }

    /// **What ρ_w copies** (6.1, 6.3): "w, the equation in hand and Ξ, and nothing else". This is the
    /// one home of that sentence: the `from` of every question of section 6 comes from here.
    /// `in_hand` is 15.2's table's variable in hand; `q` the equation in hand, where the rule has one
    /// and it is not `in_hand` itself; `left_out` what the step leaves out (the block, or Σ°). What
    /// stays is left out by [`State::movable_after`].
    pub fn copy_from(&self, in_hand: T::Var, q: Option<T::Var>, left_out: &[T::Var]) -> Segment<T> {
        let position = self
            .position(in_hand)
            .expect("the variable in hand is live (3.4)");
        let mut keys = self.movable_after(position, left_out);
        keys.push(self.delta[position].key());
        keys.extend(q);
        self.segment(&keys)
    }

    /// Puts entries into Δ, in order, so that the first stands at position `at`.
    pub fn insert(&mut self, at: usize, entries: Vec<Entry<T>>) {
        self.delta.splice(at..at, entries);
    }

    /// Takes the entry that binds `x` out of Δ: x is solved, split or opened. Its slot becomes
    /// indirect (4.2); if it was an unsolved field of the case in hand, that field is solved (3.7).
    /// (An opening sets [`FieldNow::Opened`] first. An entry of a reach, and the y of a `rec` node, go
    /// by [`State::take_out_to`].)
    pub fn take_out(&mut self, x: T::Var) -> Option<Entry<T>> {
        let entry = self.delta.remove(self.position(x)?);
        if cfg!(debug_assertions) {
            self.gone.entries.push(entry.in_a_segment());
        }
        for row in &mut self.label.rows {
            if row.own.is_some_and(|own| entry.binds(own)) {
                row.own = None;
            }
        }
        if let Some(case) = &mut self.case {
            for field in &mut case.fields {
                field.for_each_var(&mut |f| {
                    if f.holds(x) {
                        *f = FieldNow::Solved;
                    }
                });
            }
        }
        Some(entry)
    }

    /// Takes a variable out of Δ in favor of its copy: an original of a reach Σ, whose copy stands in
    /// Σ°, and the y of a `rec` node, which y' replaces (11.6, 11.7). "The copy that a recursion node
    /// makes of it" is still the variable itself (4.2): **its slot stays direct**, and holds the copy
    /// from now on ("the label's slots at Σ's places hold the copies"). The slot's VALUE follows when
    /// the node's substitution goes through. A reach and y go out this way before
    /// [`State::bind_again`] is called for Δ₂.
    pub fn take_out_to(&mut self, x: T::Var, copy: T::Var) -> Option<Entry<T>> {
        let slot = self.label.slot_of(x);
        let entry = self.take_out(x)?;
        self.label.is_bound_again(x, copy);
        if let Some(slot) = slot {
            self.label.row_mut(slot).own = Some(copy);
        }
        Some(entry)
    }

    /// [`Label::put_before`], of what stays after `x` and of `these`: a step at `x` does not bind them again. The first such step starts the list.
    pub(crate) fn leaves_before(&mut self, x: T::Var, these: &[T::Var]) {
        if self.label.plain.is_empty() {
            self.label.plain = self.live();
        }
        let after = self.position(x).map_or(self.delta.len(), |at| at + 1);
        let stay = (after..self.delta.len()).filter(|i| self.standing(*i) == Standing::Stays);
        let stay = stay.flat_map(|i| self.delta[i].binders());
        let left = Vec::from_iter(stay.chain(these.iter().copied()));
        self.label.put_before(x, &left);
    }

    /// Moves the listed entries to the end of Δ, keeping their order among themselves: "what it
    /// bound again, Ξ, stands last, in order" (3.9, (iv)).
    pub fn move_to_the_end(&mut self, keys: &[T::Var]) {
        let (moved, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.delta)
            .into_iter()
            .partition(|e| keys.contains(&e.key()));
        self.delta = kept;
        self.delta.extend(moved);
    }

    /// Puts a substitution through the whole state, by evaluation (7.9): the type of every entry
    /// from position `from` on, the equations' sides, each face and the value there, the goal, every
    /// slot's value and every present value. The TYPES of entries before `from` are left alone, by
    /// position (1.2, P3). The value at a face is another matter: it stands over all of Δ, the entries
    /// after its cube included, and changes as the goal changes (3.3, 14.1); so a cube before `from`
    /// has its values carried too, and keeps its dimensions and faces.
    ///
    /// What the rules read at every step is evaluated here. A slot's value and a present value are owed the
    /// substitution, which joins the trail, and get it when they are read ([`Carried`]). The columns' own slots are
    /// brought up to date at once: every leaf hands them over, and a value that is brought up step by step is read
    /// back once for each step, where one that waits for the leaf is read back once for each step at each leaf.
    pub fn through<S: Sem<T = T>>(&mut self, s: &mut S, rho: &Rc<Rho<T>>, from: usize) -> Ask<()> {
        for entry in &mut self.delta[from..] {
            match entry {
                Entry::Variable(v) => {
                    v.bound.ty = s.under_type(v.bound.ty, rho)?;
                    if let Role::Equation(e) = &mut v.role {
                        e.ty = s.under_type(e.ty, rho)?;
                        for side in [&mut e.target, &mut e.scrutinee] {
                            side.value = s.under(side.value, rho)?;
                            side.ty = s.under_type(side.ty, rho)?;
                        }
                    }
                }
                Entry::Cube(c) => {
                    for face in &mut c.faces {
                        face.through(s, rho)?;
                    }
                }
            }
        }
        for entry in &mut self.delta[..from] {
            if let Entry::Cube(c) = entry {
                for face in &mut c.faces {
                    face.change(s, |s, value| s.under(value, rho))?;
                }
            }
        }
        self.goal = s.under_type(self.goal, rho)?;
        self.label.trail.push(rho.clone());
        for column in 0..self.label.columns.len() {
            self.label.brought_up(s, self.label.columns[column])?;
        }
        Ok(())
    }

    /// The change of state that every step of sections 5, 7 and 8 shares (7.0, 7.9):
    ///
    /// 1. each entry of `xi` (keys, in Δ's order) gets a new binder, at its type under `puts` and the
    ///    new binders made so far;
    /// 2. the entries listed in `leave` leave Δ;
    /// 3. the whole substitution goes through the state;
    /// 4. Ξ, under its new binders and with its roles kept, stands last, in order.
    ///
    /// The new binders are made in the scope in which this is called, so `rest` must be built there.
    /// `by` is the rule, which a cube that is bound again remembers (14.5).
    pub fn bind_again<S: Sem<T = T>>(
        &mut self,
        s: &mut S,
        puts: Vec<(T::Var, T::V)>,
        leave: &[T::Var],
        xi: &[T::Var],
        by: Asked,
    ) -> Ask<BoundAgain<T>> {
        if self.nothing_leaves() {
            return crate::statement::lambda::bind_again(self, s, puts, leave, xi, by);
        }
        let from = self
            .delta
            .iter()
            .position(|e| xi.contains(&e.key()) || leave.iter().any(|x| e.binds(*x)))
            .unwrap_or(self.delta.len());
        let old: Vec<Entry<T>> = self
            .delta
            .iter()
            .filter(|e| xi.contains(&e.key()))
            .cloned()
            .collect();
        // (the old binder, the new one; a dimension's type is its own value, and is not read)
        let mut renamed: Vec<(T::Var, Bound<T>)> = Vec::new();
        // (one substitution, which grows: what the implementation prepares for it is not made anew for each entry)
        let mut rho = s.bind(&puts);
        for entry in &old {
            match entry {
                Entry::Variable(v) => {
                    let ty = s.under_type(v.bound.ty, &rho)?;
                    let new = Bound::fresh(s, ty, Hint::Like(v.bound.var));
                    rho = rho.and(v.bound.var, new.value);
                    renamed.push((v.bound.var, new));
                }
                Entry::Cube(c) => {
                    let hints: Vec<Hint<T>> = c.dims.iter().map(|d| Hint::Like(d.0)).collect();
                    let dims = s.fresh_dims(&hints);
                    for (was, (var, value)) in c.dims.iter().zip(dims) {
                        rho = rho.and(was.0, value);
                        renamed.push((
                            was.0,
                            Bound {
                                var,
                                value,
                                ty: value,
                            },
                        ));
                    }
                }
            }
        }
        for x in leave {
            self.take_out(*x);
        }
        let rho = Rc::new(rho);
        self.through(s, &rho, from)?;
        if cfg!(debug_assertions) {
            self.gone
                .entries
                .extend(old.iter().map(Entry::in_a_segment));
        }
        for (was, new) in &renamed {
            self.rename(*was, *new, by);
        }
        let keys: Vec<T::Var> = old
            .iter()
            .map(|e| {
                renamed
                    .iter()
                    .find(|(was, _)| *was == e.key())
                    .map_or(e.key(), |r| r.1.var)
            })
            .collect();
        self.move_to_the_end(&keys);
        let new = self.delta[self.delta.len() - keys.len()..].to_vec();
        // What the step's record keeps of this, and the trail; with a round figure for the record itself and its equation.
        s.holds(
            size_of::<Entry<T>>() * (old.len() + new.len())
                + size_of_val(rho.puts())
                + size_of::<Equation<T>>()
                + 256,
        );
        Ok(BoundAgain { old, new, rho })
    }

    /// An entry that is bound again is still itself (4.2, 7.9): its new binder takes the old one's
    /// place in Δ, in its slot, and in the case in hand.
    fn rename(&mut self, was: T::Var, new: Bound<T>, by: Asked) {
        self.label.is_bound_again(was, new.var);
        for entry in &mut self.delta {
            match entry {
                Entry::Variable(v) if v.bound.var == was => v.bound = new,
                Entry::Cube(c) => {
                    for dim in c.dims.iter_mut().filter(|dim| dim.0 == was) {
                        *dim = (new.var, new.value);
                        c.copied_by = Some(by);
                    }
                }
                Entry::Variable(_) => {}
            }
        }
        for row in self
            .label
            .rows
            .iter_mut()
            .filter(|row| row.own == Some(was))
        {
            row.own = Some(new.var);
        }
        if let Some(case) = &mut self.case {
            for field in &mut case.fields {
                field.for_each_var(&mut |f| match f {
                    FieldNow::Unsolved(x) | FieldNow::Spared(x) if *x == was => *x = new.var,
                    _ => {}
                });
            }
            for x in case.cubes_before.iter_mut().filter(|x| **x == was) {
                *x = new.var;
            }
        }
    }

    /// An entry as a refusal tells it (18.2).
    pub fn tell(&self, entry: &Entry<T>) -> WhyEntry<T> {
        let (ty, kind) = match entry {
            Entry::Variable(v) => {
                let kind = match v.role {
                    Role::Hypothesis { .. } | Role::Below { .. } => EntryKind::Hypothesis,
                    Role::Equation(_) => EntryKind::Equation,
                    _ => EntryKind::Variable,
                };
                (Some(v.bound.ty), kind)
            }
            Entry::Cube(_) => (None, EntryKind::Cube),
        };
        WhyEntry {
            var: entry.key(),
            slot: self.label.slot_of(entry.key()),
            ty,
            kind,
        }
    }

    /// All of Δ as a refusal tells it: `state: Vec<Entry>` in 18.3's tables. In a statement it is all of Λ, the dead
    /// too; which of them are live is told by the list that [`State::refused`] gives the refusal ([`Failed::among`]).
    pub fn told(&self) -> Vec<WhyEntry<T>> {
        self.delta.iter().map(|e| self.tell(e)).collect()
    }

    /// A live entry, by its key, as a refusal tells it.
    pub fn told_of(&self, x: T::Var) -> WhyEntry<T> {
        self.tell(&self.delta[self.position(x).expect("the entry is live (3.4)")])
    }

    /// [`Label::asked`], at the state's label; a refusal is told among the state's live binders
    /// ([`Failed::among`]).
    pub fn asked<S: Sem<T = T>, R>(
        &self,
        answer: Ask<R>,
        s: &mut S,
        by: Asked,
        about: &[Typed<T::V>],
        at: T::At,
    ) -> Result<R, FailedOf<S>> {
        (self.label.asked(answer, s, by, about, at)).map_err(|failed| self.told_here(failed))
    }

    /// [`judge::formed`], at the state's label; a refusal is told among the state's live binders.
    pub fn formed<S: Sem<T = T>>(
        &self,
        s: &mut S,
        ty: T::V,
        by: Asked,
        at: T::At,
        at_none: impl FnOnce(&mut S) -> FailedOf<S>,
    ) -> Result<(Formed<T>, judge::Elements<T>), FailedOf<S>> {
        judge::formed(s, &self.label, ty, by, at, at_none).map_err(|failed| self.told_here(failed))
    }

    /// [`Label::refused`], at the state's label, among its live binders ([`Failed::among`]).
    pub fn refused<S: Sem<T = T>>(&self, s: &mut S, why: Why<T>, at: T::At) -> FailedOf<S> {
        self.told_here(self.label.refused(s, why, at))
    }

    /// What was read of a slot or of a record's row ([`Carried`]): a stop on the way is told as one at a step's carrying is.
    pub fn carried<S: Sem<T = T>, R>(
        &self,
        read: Ask<R>,
        s: &mut S,
        at: T::At,
    ) -> Result<R, FailedOf<S>> {
        let by = Asked::new(Rule::Lowering, Premise::Carrying);
        self.asked(read, s, by, &[], at)
    }

    /// The label as it now stands, for a refusal's words ([`Label::settled`]).
    pub fn label_now<S: Sem<T = T>>(&self, s: &mut S, at: T::At) -> Result<Label<T>, FailedOf<S>> {
        self.carried(self.label.settled(s), s, at)
    }

    /// A refusal with what its words want of the state: the live binders ([`Failed::among`]), where they stand in the
    /// patterns ([`Failed::placed`]), which are hypotheses ([`Failed::with_hypotheses`]), which the proofs of equations
    /// ([`Failed::with_equations`]), and the nodes above ([`Failed::beneath`]).
    pub fn told_here<H>(&self, failed: Failed<T, H>) -> Failed<T, H> {
        failed
            .among(self.live())
            .placed(self.places())
            .with_hypotheses(self.hypotheses())
            .with_equations(self.equations())
            .beneath(Nodes {
                list: self.nodes.clone(),
                label: self.label.clone(),
            })
    }

    /// antt's own fault (18.4): the state, or what the implementation answers about it, is not what this
    /// invariant of 3.9 says.
    pub fn broken<S: Sem<T = T>>(&self, s: &mut S, invariant: Invariant, at: T::At) -> FailedOf<S> {
        let state = self.told();
        self.refused(
            s,
            Why::Internal(Fault::StateBroken { invariant, state }),
            at,
        )
    }

    /// A node above, by its number.
    pub fn node(&self, id: NodeId) -> &NodeRecord<T> {
        &self.nodes[id.0 as usize]
    }

    /// A node above, to change its record.
    pub fn node_mut(&mut self, id: NodeId) -> &mut NodeRecord<T> {
        Rc::make_mut(&mut self.nodes[id.0 as usize])
    }
}

// ---------------------------------------------------------------------------------------------
// 3.8: the initial state
// ---------------------------------------------------------------------------------------------

impl<T: Types> State<T> {
    /// The state with an empty Δ and this goal.
    pub fn empty(form: Form, goal: T::V) -> State<T> {
        State {
            delta: Vec::new(),
            goal,
            label: Label::empty(form),
            nodes: Vec::new(),
            case: None,
            gone: Segment::empty(),
            dead: Vec::new(),
            root: None,
            root_bound_from: None,
            step_names: None,
            calls_behind: None,
        }
    }

    /// Whatever a rule does to the goal, it does to the value at each face (3.3): a binder that is
    /// brought in below a boundary pushes the boundary inward (14.1, "Why nₖ is held applied").
    fn apply_the_faces<S: Sem<T = T>>(&mut self, s: &mut S, arg: T::V) -> Ask<()> {
        for entry in &mut self.delta {
            if let Entry::Cube(c) = entry {
                for face in &mut c.faces {
                    face.change(s, |s, value| s.apply(value, arg))?;
                }
            }
        }
        Ok(())
    }

    /// Brings the binder of the goal's Π into Δ, last, and makes the codomain the goal (3.8, 15.4).
    ///
    /// `false`: **the binder is a proof's, `[φ]`. Then nothing is brought in, ever, and whoever asked
    /// refuses** ([`Undesigned::Proof`]; 3.8, 15.6). That the binder is a proof is read off the type's head
    /// form, a yes that conversion and σ keep. Whether its face can hold is NOT asked: "it can" is an
    /// answer that σ turns (`[ i = 0 ]` at `i := 1`), and a rule that went on at it drew a flip of Law 2
    /// (`f : (p : ℕ × ℕ) → [ i = 0 ] → ℕ ; f (a , b) = a`, which has an opening and no split). A function
    /// of one clause of names never comes to this crate, so `h n = k n` under a proof is not touched.
    ///
    /// `known`: the sort of the binder's type, where it has been asked before ([`RootSorts`]).
    pub fn bring_in<S: Sem<T = T>>(
        &mut self,
        s: &mut S,
        dom: Dom<T>,
        cod: T::Clo,
        as_what: Brought,
        known: Option<SortOf<T::Lv>>,
    ) -> Ask<bool> {
        if let Dom::Proof(..) = dom {
            return Ok(false);
        }
        let column = matches!(as_what, Brought::Column { .. });
        let place = column.then(|| PatPlace::column(self.label.columns.len()));
        // (the rider works at the root, where nothing of Δᵍ has left or been bound again)
        let nth = self.delta.iter().filter_map(Entry::brought_in).count() as u32;
        let by_the_rider = matches!(as_what, Brought::ByTheRider);
        let (var, value, ty) = match dom {
            Dom::Dimension => {
                let (var, value) = s.fresh_dims(&[Hint::Binder(cod)])[0];
                self.apply_the_faces(s, value)?;
                self.delta.push(Entry::Cube(Cube {
                    dims: vec![(var, value)],
                    faces: Vec::new(),
                    origin: CubeOrigin::Argument,
                    copied_by: None,
                    places: vec![place],
                    brought_in: by_the_rider.then_some(nth),
                }));
                (var, value, None)
            }
            Dom::Proof(..) => unreachable!("answered above"),
            Dom::Term(ty) | Dom::Cofibration(ty) => {
                let sort = match known {
                    Some(sort) => sort,
                    None => s.sort(ty)?,
                };
                let bound = Bound::fresh(s, ty, Hint::Binder(cod));
                self.apply_the_faces(s, bound.value)?;
                let role = match as_what {
                    Brought::Column { .. } | Brought::Constraint => Role::Argument,
                    Brought::ByTheRider => Role::BroughtIn(nth),
                };
                self.delta.push(Entry::Variable(Variable {
                    bound,
                    sort,
                    role,
                    place,
                }));
                (bound.var, bound.value, Some(ty))
            }
        };
        if let Brought::Column { implicit } = as_what {
            let slot = self.label.add_whole(value, ty, Some(var), implicit);
            self.label.columns.push(slot);
        }
        self.goal = s.inst(cod, value)?;
        Ok(true)
    }

    /// The initial state (3.8). The declared type is read by head forms, one Π at a time, beside the
    /// signature's own list of how each binder is written ([`Function::binders`]; a binder beyond its
    /// end is explicit). Δ is the binders up to and including the a-th explicit one, a being
    /// [`Function::explicit`], and the binders after it up to the last one that some clause writes by
    /// name. A `[φ]` binder among them is refused ([`Undesigned::Proof`]; see [`State::bring_in`]). An extension type
    /// whose dimensions the clauses have patterns for makes a cube (14.1 (b)). Then the rider: while
    /// the goal is a pretype and a Π, its binder is brought in as well (15.4). **The root's goal
    /// comes from this rule alone.**
    pub fn initial<S: Sem<T = T>>(s: &mut S, form: Form, f: &Function<T>) -> Made<S, State<T>> {
        State::initial_knowing(s, form, f, None)
    }

    /// [`State::initial`], of a function at whose root it has run before: `known` has the sorts that it asked then.
    pub fn initial_knowing<S: Sem<T = T>>(
        s: &mut S,
        form: Form,
        f: &Function<T>,
        known: Option<&Rc<RootSorts<T>>>,
    ) -> Made<S, State<T>> {
        let mut st = State::empty(form, f.ty);
        // (the sort of the next variable's type, if it is known)
        let of_the_next = |st: &State<T>| {
            let so_far = st.delta.iter().filter_map(Entry::as_variable).count();
            known.and_then(|known| known.entries.get(so_far).copied())
        };
        let arity = |st: &State<T>, s: &mut S, declared: Option<u32>| {
            let why = Why::Arity {
                clauses: f
                    .clauses
                    .iter()
                    .map(|c| ClauseAt { id: c.id, at: c.at })
                    .collect(),
                counts: f.clauses.iter().map(|c| c.explicit.len() as u32).collect(),
                declared: declared.map(|declared| (declared, st.goal)),
            };
            Failed::new(why, st.label.clone(), f.at, s.here())
        };
        let a_proof = |st: &State<T>, s: &mut S| {
            let why = Why::NotDesigned {
                entry: None,
                what: Undesigned::Proof,
            };
            Failed::new(why, st.label.clone(), f.at, s.here())
        };
        if f.clauses.iter().any(|c| c.explicit.len() != f.explicit) {
            return Err(arity(&st, s, None).into());
        }
        // one past the last binder that some clause writes by name
        let named_until = f
            .clauses
            .iter()
            .flat_map(|c| &c.named)
            .filter_map(|n| n.positions.first().copied().flatten())
            .map(|p| p + 1)
            .max()
            .unwrap_or(0);
        let asking = |goal: T::V, premise| {
            move || {
                let asked = Asked::new(Rule::Root, premise);
                Asking::of(
                    asked,
                    vec![Typed {
                        value: goal,
                        ty: goal,
                    }],
                )
            }
        };
        let head_form = Asked::new(Rule::Root, Premise::TypeHead);
        let (mut taken, mut binders) = (0, 0);
        // (where no clause wants a binder more, the goal's head form is not asked)
        while taken < f.explicit || binders < named_until {
            let goal = st.goal;
            let (head, _) = judge::formed(s, &st.label, goal, head_form, f.at, |s| {
                arity(&st, s, Some(taken as u32))
            })?;
            let brought = match head {
                Formed::Pi { dom, cod } => {
                    let as_what = match f.binders.get(binders) {
                        Some(Plicity::Implicit) => Brought::Column { implicit: true },
                        Some(Plicity::Constraint) => Brought::Constraint,
                        Some(Plicity::Explicit) | None => {
                            taken += 1;
                            Brought::Column { implicit: false }
                        }
                    };
                    binders += 1;
                    let sort = of_the_next(&st);
                    st.bring_in(s, dom, cod, as_what, sort)
                }
                Formed::Ext { dims } if taken + dims <= f.explicit => {
                    // (An extension type hands out no binder to name a dimension after: each is named as the first
                    // clause names it, so that a refusal shows the text's own name.)
                    let written =
                        (f.clauses.first()).map(|c| (c.id, &c.explicit[taken..taken + dims]));
                    let hints: Vec<Hint<T>> = (0..dims)
                        .map(|k| match written.map(|(clause, pats)| (clause, &pats[k])) {
                            Some((
                                clause,
                                Pat::Dimension {
                                    name: Some(name),
                                    at,
                                }
                                | Pat::Variable { name, at },
                            )) => Hint::Pattern(*at, clause, *name),
                            _ => Hint::Nothing,
                        })
                        .collect();
                    taken += dims;
                    binders += dims;
                    st.bring_in_the_boundary(s, &hints).map(|()| true)
                }
                // (some of a cube's dimensions and not all: an extension type's elements bind them all at once)
                Formed::Ext { dims } if taken < f.explicit => {
                    let why = Why::TooFewDimensions {
                        clauses: f
                            .clauses
                            .iter()
                            .map(|c| ClauseAt { id: c.id, at: c.at })
                            .collect(),
                        writes: (f.explicit - taken) as u32,
                        dimensions: dims as u32,
                        left: goal,
                    };
                    return Err(Failed::new(why, st.label.clone(), f.at, s.here()).into());
                }
                _ if taken < f.explicit => return Err(arity(&st, s, Some(taken as u32)).into()),
                // (Every explicit pattern has its column; a clause names a binder further on, and what stands here
                // is no Π: an extension type, say, whose dimensions no clause takes. Nothing more is brought in.)
                _ => break,
            };
            if !settle(brought, s, asking(goal, Premise::Carrying), &st.label, f.at)? {
                return Err(a_proof(&st, s).into());
            }
        }
        let mut goals = Vec::new();
        loop {
            let goal = st.goal;
            let sort = match known.and_then(|known| known.goals.get(goals.len())) {
                Some(sort) => *sort,
                None => {
                    let sort = s.sort(goal);
                    settle(sort, s, asking(goal, Premise::GoalSort), &st.label, f.at)?
                }
            };
            goals.push(sort);
            if !sort.is_pretype() {
                break;
            }
            let (head, _) = judge::formed(s, &st.label, goal, head_form, f.at, |s| {
                let node = Asked::new(Rule::Root, Premise::GoalSort);
                st.label
                    .refused(s, Why::GoalIsAPretype { goal, node }, f.at)
            })?;
            let Formed::Pi { dom, cod } = head else {
                break;
            };
            let sort = of_the_next(&st);
            let brought = st.bring_in(s, dom, cod, Brought::ByTheRider, sort);
            if !settle(brought, s, asking(goal, Premise::Carrying), &st.label, f.at)? {
                return Err(a_proof(&st, s).into());
            }
        }
        st.root = Some(match known {
            Some(known) => known.clone(),
            None => Rc::new(RootSorts {
                entries: (st.delta.iter().filter_map(Entry::as_variable))
                    .map(|v| v.sort)
                    .collect(),
                goals,
            }),
        });
        Ok(st)
    }

    /// The sort of the goal of a STATEMENT's state, as 3.8 found it at the root: such a state's goal comes of the root's by
    /// substitution alone, and no substitution changes a sort (15.1). None in any other state: a tree's nodes give
    /// their cases goals of their own.
    pub fn goal_sort_of_a_statement(&self) -> Option<SortOf<T::Lv>> {
        let root = self.root.as_ref().filter(|_| self.nothing_leaves())?;
        root.goals.last().copied()
    }

    /// 14.1 (b): the goal is an extension type, and the clauses write patterns for its dimensions.
    /// The entry is `(ī ; φₖ ↦ uₖ)`, each dimension a column, and the goal is the family.
    fn bring_in_the_boundary<S: Sem<T = T>>(&mut self, s: &mut S, hints: &[Hint<T>]) -> Ask<()> {
        let (dims, at) = judge::opened(s, self.goal, hints)?;
        let values: Vec<T::V> = dims.iter().map(|d| d.1).collect();
        // The goal IS an extension type here, so the value at each face of a cube that stands already is
        // an element of that type: it is applied at all the dimensions together (`p @ i`, which meets
        // p's own boundary; the plain `p i` is another term, and no application at all of a `⟨i⟩ t`).
        for entry in &mut self.delta {
            if let Entry::Cube(c) = entry {
                for face in &mut c.faces {
                    face.change(s, |s, value| s.ext_apply(value, &values))?;
                }
            }
        }
        let mut places = Vec::new();
        for &(var, value) in &dims {
            places.push(Some(PatPlace::column(self.label.columns.len())));
            let slot = self.label.add_whole(value, None, Some(var), false);
            self.label.columns.push(slot);
        }
        let faces = at
            .faces
            .into_iter()
            .map(|(face, value)| Face {
                face,
                value,
                kind: FaceKind::Goal,
            })
            .collect();
        self.delta.push(Entry::Cube(Cube {
            dims,
            faces,
            origin: CubeOrigin::Goal,
            copied_by: None,
            places,
            brought_in: None,
        }));
        self.goal = at.family;
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// 3.9: the invariants
// ---------------------------------------------------------------------------------------------

impl<T: Types> State<T> {
    /// 3.9's invariants, for a debug build to check after every step. A breach is antt's own fault
    /// (18.4, `StateBroken`), and refuses nothing of the user's.
    ///
    /// What can be told from the state's own shape is told here. What needs a typing judgment or a
    /// look at a name ((i), (ii), (iii)) is handed to [`Sem::debug_check`], value by value; a breach
    /// there is a stop, so that this crate does not read the answer. (iv), that Δ's order is the
    /// order in which the term binds, is a property of the emitting code and is not checked.
    ///
    /// **In a statement** ([`State::nothing_leaves`]): (i) is held of every binder of Λ, the dead too: each stands at
    /// its type over the binders before it. (ii) holds emptily: nothing has left, and `gone` is empty; a value may
    /// spell a dead binder, which is bound in Λ (13.4, 8). (iii) is as in a tree; "live" in what the shape shows (a
    /// direct slot's variable, an unsolved field) means in Λ and not dead.
    pub fn check<S: Sem<T = T>>(&self, s: &mut S) -> Ask<Result<(), Fault<T>>> {
        if let Err(invariant) = self.check_the_shape() {
            return Ok(Err(Fault::StateBroken {
                invariant,
                state: self.told(),
            }));
        }
        let gone = &self.gone;
        let mut equations = false;
        for entry in &self.delta {
            match entry {
                Entry::Variable(v) => {
                    s.debug_check(Subject::Type(v.bound.ty), gone)?;
                    if let Role::Equation(e) = &v.role {
                        equations = true;
                        s.debug_check(Subject::Value(e.target), gone)?;
                        s.debug_check(Subject::Value(e.scrutinee), gone)?;
                    }
                }
                Entry::Cube(_) if !s.checks_what_computes() => {}
                Entry::Cube(c) => {
                    for face in &c.faces {
                        let value = Typed {
                            value: face.value,
                            ty: self.goal,
                        };
                        s.scope(|s| {
                            if !s.assume(face.face)? {
                                return Ok(());
                            }
                            s.debug_check(Subject::Value(value), gone)
                        })?;
                    }
                }
            }
        }
        s.debug_check(Subject::Type(self.goal), gone)?;
        // (iii) is said of every state in which no equation stands.
        if !equations {
            // Reading a slot's value brings it up to date, which is costly, so the read is handed over as a closure and is done only in a run that looks at it.
            for row in &self.label.rows {
                let held = |s: &mut S| {
                    let (value, ty) = row.held.read(s, &self.label.trail)?;
                    Ok(ty.map(|ty| Subject::Value(Typed { value, ty })))
                };
                s.debug_check_of(held, gone)?;
            }
        }
        Ok(Ok(()))
    }

    fn check_the_shape(&self) -> Result<(), Invariant> {
        for (i, entry) in self.delta.iter().enumerate() {
            let binders: Vec<T::Var> = match entry {
                Entry::Variable(v) => vec![v.bound.var],
                Entry::Cube(c) => c.dims.iter().map(|d| d.0).collect(),
            };
            // A cube has a dimension; no binder stands twice in Δ.
            let twice = binders
                .iter()
                .any(|x| self.delta[i + 1..].iter().any(|e| e.binds(*x)));
            if binders.is_empty() || twice {
                return Err(Invariant::Telescope);
            }
            // An equation's type is a Kan type (15.5 (b)).
            if let Entry::Variable(Variable {
                role: Role::Equation(_),
                sort,
                ..
            }) = entry
                && sort.is_pretype()
            {
                return Err(Invariant::Telescope);
            }
        }
        // A direct slot's own variable is live (4.2).
        if self
            .label
            .rows
            .iter()
            .filter_map(|row| row.own)
            .any(|x| self.position(x).is_none())
        {
            return Err(Invariant::Slots);
        }
        // An unsolved field of the case in hand is live (3.7).
        if let Some(case) = &self.case {
            let mut live = Vec::new();
            case.fields.iter().for_each(|f| f.unsolved_into(&mut live));
            if live.iter().any(|x| self.position(*x).is_none()) {
                return Err(Invariant::NamesWhatHasLeft);
            }
        }
        Ok(())
    }
}
