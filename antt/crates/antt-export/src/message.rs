// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The message under each of an item's digests (`docs/export-format.md`, section 3): SHA-256 of
//! these bytes is the digest. `tests/digests.rs` holds each to `antt_text::digest`'s.

use crate::stream::{Bytes, root};
use antt_terms::Globals;
use antt_terms::data::{DataDecl, Face};
use antt_terms::globals::{Def, DefBody};
use antt_terms::record::RecordDecl;

/// Under `antt_text::digest::Hashed::iface_hash`: the level arity and the type. A sealed constant's begins with a string of
/// its own: a reference to it has another type than one to a definition that declares the same type. A
/// proposition symbol's has a string of its own too, and its bound after the type.
pub fn def_interface<M: Bytes + Default>(g: &Globals, d: &Def) -> M {
    let mut m = M::default();
    m.str(match d.body {
        DefBody::Sealed => "antt sealed iface",
        DefBody::Symbol(_) => "antt symbol iface",
        DefBody::Checked(_) | DefBody::Assumed | DefBody::Withheld => "antt def iface",
    });
    m.u32(d.level_params);
    root(g.terms(), g, d.ty, &mut m);
    if let DefBody::Symbol(bound) = d.body {
        root(g.terms(), g, bound, &mut m);
    }
    m
}

/// Under `antt_text::digest::Hashed::body_hash`: the body, with no level arity; for a definition that has none, a fixed
/// string. `None` if the body is withheld, which has no message.
pub fn def_body<M: Bytes + Default>(g: &Globals, d: &Def) -> Option<M> {
    let mut m = M::default();
    match d.body {
        DefBody::Checked(body) => {
            m.str("antt def body");
            root(g.terms(), g, body, &mut m);
        }
        DefBody::Assumed => m.str("antt def assumed"),
        DefBody::Sealed => m.str("antt def sealed"),
        DefBody::Symbol(_) => m.str("antt def symbol"),
        DefBody::Withheld => return None,
    }
    Some(m)
}

/// Under `antt_text::digest::Hashed::record_hash`.
pub fn record<M: Bytes + Default>(g: &Globals, r: &RecordDecl) -> M {
    let (ts, mut m) = (g.terms(), M::default());
    m.str("antt record decl");
    m.str(&r.name);
    m.u32(r.level_params);
    m.level(&r.level);
    root(ts, g, r.formation_ty, &mut m);
    for run in [r.params, r.fields] {
        m.count(run.len());
        for k in 0..run.len() {
            let (f, a) = ts.field(run, k);
            m.str(&ts.name_str(f));
            root(ts, g, a, &mut m);
        }
    }
    m
}

/// Under `antt_text::digest::Hashed::data_hash`: what the kernel DERIVED from the signature, not the signature.
pub fn data<M: Bytes + Default>(g: &Globals, d: &DataDecl) -> M {
    let (ts, mut m) = (g.terms(), M::default());
    m.str("antt data decl");
    m.u32(d.level_params);
    m.level(&d.level);
    m.count(d.sorts.len());
    for s in &d.sorts {
        m.str(&s.name);
        m.u32(s.nindices);
        root(ts, g, s.formation_ty, &mut m);
        root(ts, g, s.elim_ty, &mut m);
    }
    m.count(d.cons.len());
    for c in &d.cons {
        m.str(&c.name);
        m.u32(c.sort);
        m.u32(c.dims);
        root(ts, g, c.ctor_ty, &mut m);
        root(ts, g, c.ctor_tm, &mut m);
        if let Some(p) = &c.path {
            m.count(p.boundary.len());
            for &(face, t) in &p.boundary {
                for x in match face {
                    Face::End { dim, end } => [0, dim, u32::from(end)],
                    Face::Diag { lo, hi } => [1, lo, hi],
                } {
                    m.u32(x);
                }
                root(ts, g, t, &mut m);
            }
        }
        root(ts, g, c.iota.lhs, &mut m);
        root(ts, g, c.iota.rhs, &mut m);
    }
    m
}
