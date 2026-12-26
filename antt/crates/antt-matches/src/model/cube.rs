// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Dimensions and faces of the model (section 14's Notation; 2.4's judgment on two dimensions; 2.6a).
//!
//! **A dimension** is 0, 1 or a variable at 𝕀. **A face** is a cofibration in disjunctive normal form: a list
//! of disjuncts, each a list of atoms `i = 0`, `i = 1`, `i = j` or φ, a cofibration VARIABLE, which can only be
//! of Γ or a binder's own. ⊤ is the one empty disjunct, ⊥ no disjunct. Every face that is made is simplified: a
//! disjunct that cannot hold is dropped, and one that holds emptily makes the whole ⊤.
//!
//! **A restriction** of the context ([`crate::sem::Sem::assume`]) is a SUBSTITUTION: `i = 0` puts 0 for i, `i = j`
//! puts one variable for the other, φ puts ⊤ for φ. The model's values are normal forms, and substitution
//! normalizes again; so "under the face" is: every judgment first puts the restriction through what it
//! is handed ([`Model::forced`]). Of the Kan operations the model has `coe` alone, and it is the parent module's.

use super::{Model, Node, Val, VarId};
use crate::sem::Ask;

/// A face: a position in the model's table of faces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Face(pub(super) u32);

/// An atom of a face.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Atom {
    /// `i = 0` (false) or `i = 1` (true).
    End(VarId, bool),
    /// `i = j`, the variable that was made first standing first.
    Same(VarId, VarId),
    /// φ.
    Holds(VarId),
}

/// A face's disjuncts.
pub(super) type Disjuncts = Vec<Vec<Atom>>;

/// A dimension, as a face's atoms are made of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dim {
    End(bool),
    Var(VarId),
}

impl Model {
    pub(super) fn disjuncts(&self, face: Face) -> &Disjuncts {
        &self.faces[face.0 as usize]
    }

    fn put_face(&mut self, mut disjuncts: Disjuncts) -> Face {
        if disjuncts.iter().any(Vec::is_empty) {
            disjuncts = vec![Vec::new()];
        }
        disjuncts.sort();
        disjuncts.dedup();
        self.faces.push(disjuncts);
        Face((self.faces.len() - 1) as u32)
    }

    fn dim_of(&self, r: Val) -> Dim {
        match *self.node(r) {
            Node::Dim(end) => Dim::End(end),
            Node::Var(x) => Dim::Var(x),
            _ => panic!("a dimension is 0, 1 or a variable"),
        }
    }

    /// One disjunct, simplified: `None` if it cannot hold. The equations between variables are put through the
    /// rest, so that `i = j ∧ i = 0 ∧ j = 1` is seen to be false.
    fn conjunction(atoms: Vec<Atom>) -> Option<Vec<Atom>> {
        let (mut todo, mut same, mut out) = (atoms, Vec::new(), Vec::new());
        // which variable stands for each: a variable that was made earlier stands for a later one
        let stands_for = |same: &[(VarId, VarId)], mut x: VarId| {
            while let Some((to, _)) = same.iter().find(|(_, from)| *from == x) {
                x = *to;
            }
            x
        };
        todo.sort();
        for atom in &todo {
            if let Atom::Same(i, j) = *atom {
                let (i, j) = (stands_for(&same, i), stands_for(&same, j));
                match i.0.cmp(&j.0) {
                    std::cmp::Ordering::Less => same.push((i, j)),
                    std::cmp::Ordering::Greater => same.push((j, i)),
                    std::cmp::Ordering::Equal => {}
                }
            }
        }
        for atom in todo {
            match atom {
                Atom::End(i, end) => out.push(Atom::End(stands_for(&same, i), end)),
                Atom::Holds(phi) => out.push(atom_holds(phi)),
                Atom::Same(..) => {}
            }
        }
        // each later variable is told once, against the one that stands for it in the end
        let later: Vec<VarId> = same.iter().map(|(_, from)| *from).collect();
        out.extend(
            later
                .into_iter()
                .map(|from| Atom::Same(stands_for(&same, from), from)),
        );
        out.sort();
        out.dedup();
        let clash = out
            .iter()
            .any(|a| matches!(*a, Atom::End(i, true) if out.contains(&Atom::End(i, false))));
        (!clash).then_some(out)
    }

    /// ⊤.
    pub fn face_top(&mut self) -> Face {
        self.put_face(vec![Vec::new()])
    }

    /// ⊥.
    pub fn face_bottom(&mut self) -> Face {
        self.put_face(Vec::new())
    }

    /// `r = s`, of two dimensions.
    pub fn face_eq(&mut self, r: Val, s: Val) -> Face {
        let atom = match (self.dim_of(r), self.dim_of(s)) {
            (Dim::End(a), Dim::End(b)) if a == b => return self.face_top(),
            (Dim::End(_), Dim::End(_)) => return self.face_bottom(),
            (Dim::Var(i), Dim::End(end)) | (Dim::End(end), Dim::Var(i)) => Atom::End(i, end),
            (Dim::Var(i), Dim::Var(j)) if i == j => return self.face_top(),
            (Dim::Var(i), Dim::Var(j)) => Atom::Same(i.min_by_key(j), i.max_by_key(j)),
        };
        self.put_face(vec![vec![atom]])
    }

    /// φ, a cofibration variable.
    pub fn face_of_a_variable(&mut self, phi: VarId) -> Face {
        self.put_face(vec![vec![Atom::Holds(phi)]])
    }

    /// `φ ∨ ψ ∨ …`.
    pub fn face_or(&mut self, faces: &[Face]) -> Face {
        let all = faces
            .iter()
            .flat_map(|f| self.disjuncts(*f).clone())
            .collect();
        self.put_face(all)
    }

    /// `φ ∧ ψ ∧ …`.
    pub fn face_and(&mut self, faces: &[Face]) -> Face {
        let mut all: Disjuncts = vec![Vec::new()];
        for face in faces {
            let with = self.disjuncts(*face).clone();
            all = (all.iter())
                .flat_map(|one| {
                    with.iter()
                        .map(move |more| [one.clone(), more.clone()].concat())
                })
                .filter_map(Model::conjunction)
                .collect();
        }
        self.put_face(all)
    }

    /// Whether the face holds wherever it is asked: it IS ⊤.
    pub fn face_is_top(&self, face: Face) -> bool {
        self.disjuncts(face).iter().any(Vec::is_empty)
    }

    /// Whether it holds nowhere: it IS ⊥.
    pub fn face_is_bottom(&self, face: Face) -> bool {
        self.disjuncts(face).is_empty()
    }

    /// A face under a substitution, simplified.
    pub(super) fn face_under(&mut self, face: Face, map: &[(VarId, Val)]) -> Face {
        if map.is_empty() {
            return face;
        }
        let at = |m: &Model, x: VarId| {
            map.iter()
                .find(|(y, _)| *y == x)
                .map(|(_, to)| m.node(*to).clone())
        };
        let mut out = Vec::new();
        for disjunct in self.disjuncts(face).clone() {
            // each atom becomes a face; the disjunct is their conjunction
            let mut parts = Vec::new();
            for atom in disjunct {
                let dim = |m: &mut Model, x: VarId| match at(m, x) {
                    Some(node) => m.put(node),
                    None => m.put(Node::Var(x)),
                };
                parts.push(match atom {
                    Atom::End(i, end) => {
                        let (r, s) = (dim(self, i), self.put(Node::Dim(end)));
                        self.face_eq(r, s)
                    }
                    Atom::Same(i, j) => {
                        let (r, s) = (dim(self, i), dim(self, j));
                        self.face_eq(r, s)
                    }
                    Atom::Holds(phi) => match at(self, phi) {
                        Some(Node::Cof(to)) => to,
                        Some(Node::Var(psi)) => self.face_of_a_variable(psi),
                        Some(_) => panic!("a cofibration is put for a cofibration variable"),
                        None => self.face_of_a_variable(phi),
                    },
                });
            }
            out.push(self.face_and(&parts));
        }
        self.face_or(&out)
    }

    /// One disjunct as a substitution: what [`crate::sem::Sem::assume`] adds to the restriction.
    pub(super) fn as_a_substitution(&mut self, disjunct: &[Atom]) -> Vec<(VarId, Val)> {
        let top = self.face_top();
        disjunct
            .iter()
            .map(|atom| match *atom {
                Atom::End(i, end) => (i, self.put(Node::Dim(end))),
                Atom::Same(i, j) => (j, self.put(Node::Var(i))),
                Atom::Holds(phi) => (phi, self.put(Node::Cof(top))),
            })
            .collect()
    }

    /// Adds to the restriction, and puts what is added through what stood: so that the whole is one
    /// substitution, applied once.
    pub(super) fn restrict(&mut self, more: Vec<(VarId, Val)>) -> Ask<()> {
        for k in 0..self.restricted.len() {
            let (x, to) = self.restricted[k];
            self.restricted[k] = (x, self.subst(to, &more)?);
        }
        self.restricted.extend(more);
        Ok(())
    }

    /// A value as it is under the faces that are assumed.
    pub(super) fn forced(&mut self, v: Val) -> Ask<Val> {
        if self.restricted.is_empty() {
            return Ok(v);
        }
        let map = self.restricted.clone();
        self.subst(v, &map)
    }

    /// A face as it is under the faces that are assumed.
    pub(super) fn forced_face(&mut self, face: Face) -> Face {
        let map = self.restricted.clone();
        self.face_under(face, &map)
    }

    /// Whether φ entails ψ: under each disjunct of φ, ψ is ⊤.
    fn entails(&mut self, phi: Face, psi: Face) -> bool {
        self.disjuncts(phi).clone().iter().all(|disjunct| {
            let map = self.as_a_substitution(disjunct);
            let under = self.face_under(psi, &map);
            self.face_is_top(under)
        })
    }

    /// Whether two faces are one: each entails the other.
    pub(super) fn faces_are_one(&mut self, phi: Face, psi: Face) -> bool {
        self.entails(phi, psi) && self.entails(psi, phi)
    }

    /// The variables that a face names.
    pub(super) fn face_names(&self, face: Face) -> Vec<VarId> {
        (self.disjuncts(face).iter().flatten())
            .flat_map(|atom| match *atom {
                Atom::End(i, _) | Atom::Holds(i) => vec![i],
                Atom::Same(i, j) => vec![i, j],
            })
            .collect()
    }

    /// A face as antt writes it.
    pub(super) fn show_face(&self, face: Face) -> String {
        self.show_face_by(face, &|x| self.shown_name(x))
    }

    /// The same, with each variable named by `name`.
    pub(super) fn show_face_by(&self, face: Face, name: &dyn Fn(VarId) -> String) -> String {
        let atom = |a: &Atom| match *a {
            Atom::End(i, end) => format!("{} = {}", name(i), u8::from(end)),
            Atom::Same(i, j) => format!("{} = {}", name(i), name(j)),
            Atom::Holds(phi) => name(phi),
        };
        let disjuncts = self.disjuncts(face);
        match disjuncts.as_slice() {
            [] => "0 = 1".to_owned(),
            [one] if one.is_empty() => "0 = 0".to_owned(),
            [one] => one.iter().map(atom).collect::<Vec<_>>().join(" ∧ "),
            many => (many.iter())
                .map(|d| format!("({})", d.iter().map(atom).collect::<Vec<_>>().join(" ∧ ")))
                .collect::<Vec<_>>()
                .join(" ∨ "),
        }
    }
}

fn atom_holds(phi: VarId) -> Atom {
    Atom::Holds(phi)
}

impl VarId {
    fn min_by_key(self, other: VarId) -> VarId {
        if self.0 <= other.0 { self } else { other }
    }

    fn max_by_key(self, other: VarId) -> VarId {
        if self.0 <= other.0 { other } else { self }
    }
}
