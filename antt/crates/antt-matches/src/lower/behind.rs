// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! 14.4 (a)'s term: a split of x behind a cube κ, by an eliminator into the type of κ and of all that it binds.
//!
//! The ordinary term is an eliminator stuck on x, which is no nₖ. So x is eliminated into `B(κ Δ' Δ₂ ; G)`, whose elements are nₖ on φₖ by the
//! boundary of an extension type:
//!
//! `elim_X ps (λ x'. B(κ Δ' Δ₂ ; G)[x″/x]) [ c Δc H̄ ↦ λ κ Δ'. (λ Δ₂. M)[Δc″/Δc , h̄″/h̄] ] x κ Δ' Δ₂`
//!
//! x' has X's parameters at κ's dimensions outside, and the type binds κ anew: **x″ is x' carried there**, by a `coe` for each of the
//! dimensions, though X's type vary along none of it: that is no question for a term to turn on. At a constructor that computes: `(c Δc)″` is `c Δc″`. M is the subtree of the ordinary case, over κ's own dimensions; a
//! hypothesis of it is `h″ = H κ Δ'`, the call at the dimensions bound anew. At the dimensions outside each `coe` is the identity, so each clause holds by
//! computation, its calls too.

use crate::deriv::{Behind, CaseStart, Split, SplitForm};
use crate::sem::{Ask, Bound, ElimHead, Hint, Sem, Tm, V, Var};
use crate::state::{Cube, Entry};

use super::nodes::indices_and_scrutinee;
use super::{apply_over, lam_over, level_over, pi_over_with, quote_all};

/// What stands for each dimension of κ and Δ'.
type Now<S> = [(Var<S>, V<S>)];

/// `t″`: `t`, an element of x's type, carried to `now`, by one `coe` after the other.
fn carried<S: Sem>(
    s: &mut S,
    (x, behind): (&Bound<S::T>, &Behind<S::T>),
    now: &Now<S>,
    mut t: Tm<S>,
) -> Ask<Tm<S>> {
    let mut puts = Vec::with_capacity(behind.along.len());
    for &i in &behind.along {
        let to = (now.iter().find(|it| it.0 == i)).expect("each dimension is bound anew");
        t = s.scope(|s| {
            let z = s.fresh_dims(&[Hint::Like(i)])[0];
            let rho = s.bind(&[&puts[..], &[(i, z.1)]].concat());
            let line = s.under_type(x.ty, &rho)?;
            let line = s.quote_type(line)?;
            let (from, to) = (s.var(i), s.quote(to.1)?);
            Ok(s.coe(from, to, z.0, line, t))
        })?;
        puts.push(*to);
    }
    Ok(t)
}

/// `κ Δ' Δ₂`: what the motive binds, and what the eliminator is applied to.
fn from_the_cube_on<S: Sem>(split: &Split<S::T>, behind: &Behind<S::T>) -> Vec<Entry<S::T>> {
    [&behind.before[..], &split.parts().frame.xi].concat()
}

/// The motive, with its level.
pub fn motive<S: Sem>(
    s: &mut S,
    split: &Split<S::T>,
    behind: &Behind<S::T>,
) -> Ask<ElimHead<S::T>> {
    let p = split.parts();
    let xi = from_the_cube_on::<S>(split, behind);
    let motive = s.scope(|s| {
        let scrutinee = indices_and_scrutinee(s, split)?.1;
        let body = pi_over_with(s, Vec::new(), &xi, p.frame.goal, |s, k, rho| {
            if k != behind.before.len() {
                return Ok(rho);
            }
            let there = s.var(scrutinee.var);
            let there = carried(s, (&p.x, behind), rho.puts(), there)?;
            let there = s.eval(&there)?;
            Ok(rho.and(p.x.var, there))
        })?;
        Ok(s.lam(scrutinee.var, body))
    })?;
    Ok(ElimHead {
        sort: p.data.sort,
        levels: p.data.levels.clone(),
        motive_level: level_over(s, &xi, p.frame.goal_level),
        ps: quote_all(s, p.data.ps.iter().map(|param| param.value))?,
        motive,
        siblings: Vec::new(),
    })
}

/// What a method binds beneath Δc H̄: κ and Δ', the reach among them by its copies.
pub struct Anew<S: Sem> {
    entries: Vec<Entry<S::T>>,
    /// The new dimensions, for the old.
    now: Vec<(Var<S>, V<S>)>,
    /// The same, by their variables.
    renamed: Vec<(Var<S>, Var<S>)>,
}

/// Binds κ and Δ' anew. M names every variable of Δ' as it stood, so these keep their binders.
pub fn anew<S: Sem>(
    s: &mut S,
    split: &Split<S::T>,
    behind: &Behind<S::T>,
    copies: &[Entry<S::T>],
) -> Anew<S> {
    let reach = &split.parts().reach;
    let (mut entries, mut now, mut renamed) = (Vec::new(), Vec::new(), Vec::new());
    for entry in &behind.before {
        let copy = reach.iter().position(|it| it.key() == entry.key());
        let mut entry = copy.map_or(entry, |k| &copies[k]).clone();
        if copy.is_none()
            && let Entry::Cube(Cube { dims, .. }) = &mut entry
        {
            let hints = Vec::from_iter(dims.iter().map(|i| Hint::Like(i.0)));
            let new = s.fresh_dims(&hints);
            for (was, new) in dims.iter().zip(&new) {
                now.push((was.0, new.1));
                renamed.push((was.0, new.0));
            }
            *dims = new;
        }
        entries.push(entry);
    }
    Anew {
        entries,
        now,
        renamed,
    }
}

/// `(c Δc)″` as a value, with its type; `whole` is `c Δc`.
pub fn there<S: Sem>(
    s: &mut S,
    split: &Split<S::T>,
    behind: &Behind<S::T>,
    anew: &Anew<S>,
    whole: Tm<S>,
) -> Ask<(V<S>, V<S>)> {
    let x = &split.parts().x;
    let there = carried(s, (x, behind), &anew.now, whole)?;
    let rho = s.bind(&anew.now);
    Ok((s.eval(&there)?, s.under_type(x.ty, &rho)?))
}

/// What c's method has beneath its own Δc and H̄, of which `hypotheses` are the latter, by the positions of their fields. `case` is the ordinary case, `body` its M,
/// and `fields` Δc″.
pub fn method<S: Sem>(
    s: &mut S,
    split: &Split<S::T>,
    (case, body): (&CaseStart<S::T>, Tm<S>),
    anew: Anew<S>,
    fields: &[V<S>],
    hypotheses: &[(usize, Var<S>)],
) -> Ask<Tm<S>> {
    let body = lam_over(s, &case.after, body);
    let mut term = s.renamed(anew.renamed, body);
    let puts = case
        .fields
        .iter()
        .zip(fields)
        .map(|(z, there)| (z.var, *there));
    let rho = s.bind(&Vec::from_iter(anew.now.into_iter().chain(puts)));
    for (k, z) in case.fields.iter().enumerate().rev() {
        if split.parts().form == SplitForm::Ind
            && let Some((_, h)) = case.hypotheses.iter().find(|h| h.0 == k)
            && let Some((_, own)) = hypotheses.iter().find(|h| h.0 == k)
        {
            let own = s.var(*own);
            let mut value = apply_over(s, own, Vec::new(), &anew.entries);
            if !case.copies.is_empty() {
                value = apply_over(s, value, Vec::new(), &case.after);
                value = lam_over(s, &case.after, value);
                value = lam_over(s, &case.copies, value);
            }
            let ty = s.under_type(h.ty, &rho)?;
            let ty = s.quote_type(ty)?;
            term = s.let_in(h.var, ty, value, term);
        }
        let ty = s.under_type(z.ty, &rho)?;
        let (ty, value) = (s.quote_type(ty)?, s.quote(fields[k])?);
        term = s.let_in(z.var, ty, value, term);
    }
    Ok(lam_over(s, &anew.entries, term))
}

/// The whole term.
pub fn split<S: Sem>(
    s: &mut S,
    split: &Split<S::T>,
    behind: &Behind<S::T>,
    head: &ElimHead<S::T>,
    methods: Vec<Tm<S>>,
) -> Tm<S> {
    let x = s.var(split.parts().x.var);
    let elim = s.elim(head, methods, Vec::new(), x);
    let xi = from_the_cube_on::<S>(split, behind);
    apply_over(s, elim, Vec::new(), &xi)
}
