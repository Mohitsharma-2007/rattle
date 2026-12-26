// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The lowering: conventions, binders, levels, and every emitted form (section 9).
//!
//! The emitting code takes the records of [`crate::deriv`] and picks nothing. It is sealed like the
//! deciding code (19.6). A function here that can stop (a read-back, an evaluation, a
//! derived definition) answers through [`Ask`], and it refuses nothing. Whoever calls it settles the stop
//! ([`crate::stop::settle`]), with [`crate::sem::Rule::Lowering`] for the rule.
//!
//! **Levels:** it reads them off types and joins them, and compares none. A level can still be open here, or be
//! instantiated later, so none picks a term's form: `no_confusion`'s padding goes by the declaration (9.5).
//!
//! `pi_over` also asks [`Sem::assume`], at each face of a cube: it reads the face's value back under the face
//! (14.1), and it leaves out of the extension type a face that cannot hold.
//!
//! **How a term is built.** A record holds values. What a motive binds for itself (w' and q' of 7.9, α
//! of 7.2 and 7.7, the ȳ and x' of 5.1, the new binders of a `Π Ξ`) is made here by
//! [`Sem::fresh`], in a [`Sem::scope`] that ends with the motive. The values are put through the
//! substitution that sends the old binders to those, read back, and bound. So a type is never taken
//! apart: it is evaluated somewhere else and read back there.
//!
//! The files: this one has 9.3 (`Π Ξ`, `λ Ξ`, the application to Ξ) and 9.5's join of levels;
//! [`carry`] has 9.2; `steps` the terms of sections 7 and 8.2; `nodes` those of 5.1, 8.1, 9.7, 11.6,
//! 11.7, 11.9.6 and 15.4; [`behind`] 14.4 (a)'s.

use crate::sem::{Ask, Bound, Hint, Lv, Rho, Sem, SortOf, Tm, Types, V, Var};
use crate::state::{Entry, Face};

pub mod behind;
pub mod carry;
mod family;
mod nodes;
mod steps;
#[cfg(test)]
mod tests;

pub use family::{ap_at_the_forced, the_free_fields};
pub use nodes::{
    OwnArguments, below_type, beneath_the_front, bound_beneath_the_eliminator,
    indices_and_scrutinee, leaf, left_type, member, method, motive, named_above, named_at_the_root,
    opening, over_the_fields, rec, rec_below, split, split_at_the_root, split_in_a_step, step_of,
};
pub use steps::{RecordShape, record_ap, record_rest_type, step, steps};

/// A binder that a `Π Ξ` has made for itself.
enum Rebound<T: Types> {
    /// `(z : dom) →`.
    Variable { var: T::Var, dom: T::Tm },
    /// `(ī : 𝕀) → … [ φₖ ↦ … ]`: the new dimensions, and the old cube's faces with their values.
    Cube {
        dims: Vec<T::Var>,
        faces: Vec<Face<T>>,
    },
}

impl<T: Types> Rebound<T> {
    /// `λ` over this binder.
    fn lam<S: Sem<T = T>>(&self, s: &mut S, body: T::Tm) -> T::Tm {
        match self {
            Rebound::Variable { var, .. } => s.lam(*var, body),
            Rebound::Cube { dims, .. } => s.ext_lam(dims, body),
        }
    }
}

/// `Π Ξ[puts]. G[puts]` (9.3; section 14's `B(Ξ ; G)`). `xi` is Ξ as it stood, in the state's order, with
/// nothing in it that stays; `puts` is what the caller's own binders stand for (`[w'/w , q'/q]`,
/// `[x̂/x]`). Each entry gets a new binder, and later types are stated over the new binders.
///
/// A cube gives the extension type over its dimensions of all that follows it; its values at faces,
/// which the state holds applied (3.3), are abstracted over what follows the cube, as the goal is.
pub(crate) fn pi_over<S: Sem>(
    s: &mut S,
    puts: Vec<(Var<S>, V<S>)>,
    xi: &[Entry<S::T>],
    goal: V<S>,
) -> Ask<Tm<S>> {
    pi_over_with(s, puts, xi, goal, |_, _, rho| Ok(rho))
}

/// [`pi_over`], where `more` can put values that name the new binders: it is called with how many entries have been bound anew, none and all among them.
pub(crate) fn pi_over_with<S: Sem>(
    s: &mut S,
    puts: Vec<(Var<S>, V<S>)>,
    xi: &[Entry<S::T>],
    goal: V<S>,
    more: impl Fn(&mut S, usize, Rho<S::T>) -> Ask<Rho<S::T>>,
) -> Ask<Tm<S>> {
    s.scope(|s| {
        let mut made: Vec<Rebound<S::T>> = Vec::with_capacity(xi.len());
        // (one substitution, which grows: [`crate::sem::Rho::and`])
        let mut rho = s.bind(&puts);
        for entry in xi {
            rho = more(s, made.len(), rho)?;
            match entry {
                Entry::Variable(v) => {
                    let ty = s.under_type(v.bound.ty, &rho)?;
                    let new = Bound::fresh(s, ty, Hint::Like(v.bound.var));
                    rho = rho.and(v.bound.var, new.value);
                    let dom = s.quote_type(ty)?;
                    made.push(Rebound::Variable { var: new.var, dom });
                }
                Entry::Cube(c) => {
                    let hints: Vec<Hint<S::T>> = c.dims.iter().map(|d| Hint::Like(d.0)).collect();
                    let dims = s.fresh_dims(&hints);
                    for (was, new) in c.dims.iter().zip(&dims) {
                        rho = rho.and(was.0, new.1);
                    }
                    made.push(Rebound::Cube {
                        dims: dims.iter().map(|d| d.0).collect(),
                        faces: c.faces.clone(),
                    });
                }
            }
        }
        rho = more(s, made.len(), rho)?;
        let goal = s.under_type(goal, &rho)?;
        let mut ty = s.quote_type(goal)?;
        for i in (0..made.len()).rev() {
            ty = match &made[i] {
                Rebound::Variable { var, dom } => s.pi(*var, dom.clone(), ty),
                Rebound::Cube { dims, faces } => {
                    let mut at_faces = Vec::with_capacity(faces.len());
                    for &(mut moved) in faces {
                        moved.through(s, &rho)?;
                        let Face { face, value, .. } = moved;
                        // The value at φₖ stands under φₖ alone (14.1), so it is read back there.
                        let value = s.scope(|s| {
                            Ok(if s.assume(face)? {
                                Some(s.quote(value)?)
                            } else {
                                None
                            })
                        })?;
                        // The face stands over the cube's own new dimensions, so in general it can hold.
                        // If the context says that it cannot, the face is left out and nothing is demanded there.
                        let Some(value) = value else {
                            continue;
                        };
                        let value = made[i + 1..]
                            .iter()
                            .rev()
                            .fold(value, |value, later| later.lam(s, value));
                        at_faces.push((face, value));
                    }
                    s.ext(dims, ty, at_faces)
                }
            };
        }
        Ok(ty)
    })
}

/// `λ Ξ[puts]. value[puts]`, over new binders, as [`pi_over`] makes the type of it.
pub(crate) fn value_over<S: Sem>(
    s: &mut S,
    puts: &[(Var<S>, V<S>)],
    xi: &[Entry<S::T>],
    value: V<S>,
) -> Ask<Tm<S>> {
    s.scope(|s| {
        let (mut rho, mut anew) = (s.bind(puts), xi.to_vec());
        for entry in &mut anew {
            match entry {
                Entry::Variable(v) => {
                    let was = v.bound.var;
                    let ty = s.under_type(v.bound.ty, &rho)?;
                    v.bound = Bound::fresh(s, ty, Hint::Like(was));
                    rho = rho.and(was, v.bound.value);
                }
                Entry::Cube(c) => {
                    let hints: Vec<Hint<S::T>> = c.dims.iter().map(|d| Hint::Like(d.0)).collect();
                    let dims = s.fresh_dims(&hints);
                    for (was, new) in c.dims.iter().zip(&dims) {
                        rho = rho.and(was.0, new.1);
                    }
                    c.dims = dims;
                }
            }
        }
        let value = s.under(value, &rho)?;
        let value = s.quote(value)?;
        Ok(lam_over(s, &anew, value))
    })
}

/// `λ Ξ. body` (9.3): a variable by its binder, a cube by `λ ī`, which is the abstraction of its extension
/// type. `xi` carries the very binders that `body` names.
pub(crate) fn lam_over<S: Sem>(s: &mut S, xi: &[Entry<S::T>], body: Tm<S>) -> Tm<S> {
    xi.iter().rev().fold(body, |body, entry| match entry {
        Entry::Variable(v) => s.lam(v.bound.var, body),
        Entry::Cube(c) => {
            let dims: Vec<Var<S>> = c.dims.iter().map(|i| i.0).collect();
            s.ext_lam(&dims, body)
        }
    })
}

/// `λ` over plain binders, in order.
pub(crate) fn lam_all<S: Sem>(
    s: &mut S,
    binders: impl DoubleEndedIterator<Item = Var<S>>,
    body: Tm<S>,
) -> Tm<S> {
    binders.rev().fold(body, |body, x| s.lam(x, body))
}

/// `Π` over plain binders, in order, each at the read-back of its type.
pub(crate) fn pi_all<S: Sem>(s: &mut S, binders: &[Bound<S::T>], cod: Tm<S>) -> Ask<Tm<S>> {
    let mut ty = cod;
    for b in binders.iter().rev() {
        let dom = s.quote_type(b.ty)?;
        ty = s.pi(b.var, dom, ty);
    }
    Ok(ty)
}

/// `f args Ξ`, `f args` of type `Π Ξ. G` (9.3): a variable for a variable, ī for a cube. The kernel has two
/// applications at a dimension, and the term says which: `Π Ξ` binds a cube by its extension type, so all of
/// a cube's dimensions go at once, by the application of that type, between the plain arguments.
/// This one builds a term; `apply_over` in `crate::faces` is the same rule on values.
pub(crate) fn apply_over<S: Sem>(
    s: &mut S,
    f: Tm<S>,
    args: Vec<Tm<S>>,
    xi: &[Entry<S::T>],
) -> Tm<S> {
    let (mut term, mut plain) = (f, args);
    for entry in xi {
        match entry {
            Entry::Variable(v) => plain.push(s.var(v.bound.var)),
            Entry::Cube(c) => {
                term = apply(s, term, std::mem::take(&mut plain));
                let dims = c.dims.iter().map(|i| s.var(i.0)).collect();
                term = s.ext_app(term, dims);
            }
        }
    }
    apply(s, term, plain)
}

/// The entries as PLAIN arguments, a dimension too: what a function from 𝕀, a pretype, is applied to. So is
/// 9.7's `e Δᵍ`: `Π Δᵍ. G` is the pretype goal itself (15.4), no extension type.
pub(crate) fn args_of<S: Sem>(s: &mut S, entries: &[Entry<S::T>]) -> Vec<Tm<S>> {
    let mut args = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            Entry::Variable(v) => args.push(s.var(v.bound.var)),
            Entry::Cube(c) => args.extend(c.dims.iter().map(|i| s.var(i.0))),
        }
    }
    args
}

/// `f args`; f itself at no argument.
pub(crate) fn apply<S: Sem>(s: &mut S, f: Tm<S>, args: Vec<Tm<S>>) -> Tm<S> {
    if args.is_empty() { f } else { s.app(f, args) }
}

/// The read-back of each value.
pub(crate) fn quote_all<S: Sem>(
    s: &mut S,
    values: impl IntoIterator<Item = V<S>>,
) -> Ask<Vec<Tm<S>>> {
    values.into_iter().map(|v| s.quote(v)).collect()
}

/// 9.5: the level of `Π Ξ. G`, where `G : Type base`: `base` joined with the level of each type that is
/// bound. A cube binds dimensions, which have no level.
pub(crate) fn level_over<S: Sem>(s: &mut S, xi: &[Entry<S::T>], base: Lv<S>) -> Lv<S> {
    xi.iter()
        .filter_map(Entry::as_variable)
        .fold(base, |level, v| match v.sort {
            SortOf::Kan(l) => s.lv_join(level, l),
            // An entry at a pretype stays (3.4), so it is in no Ξ.
            SortOf::Pretype => level,
        })
}
