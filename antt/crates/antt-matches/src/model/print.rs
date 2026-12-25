// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! A printer of the model's terms as antt's own surface text, so that antt's kernel can judge what
//! this crate emits before the real implementation of `Sem` exists.
//!
//! The form is that of the specification's run texts (`spec/texts/TR1-tail/Lib.antt`): an eliminator
//! is `elim x as P [ c a (t → h) ↦ … | … ]`, with a case for each constructor, whose binders are the
//! method's own λs; J, J' and the derived definitions by their names, a derived definition's κ in
//! braces. Everything is bracketed. **A binder's name is made unique** by its number, written in
//! subscript digits: the model's names repeat, and the surface has no way to tell two apart. A
//! variable of Γ keeps its name.

use std::rc::Rc;

use super::{ConId, Face, JForm, Model, Prim, SortId, Term, Val, VarId, Zone, prelude};

/// `the A t` (8.1) has no surface form. A text that has one among its terms begins with this line.
pub const THE: &str = "abbrev the {ℓ} : (A : Type ℓ) → A → A\nthe A x = x\n";

impl Model {
    fn antt_name(&self, x: VarId) -> String {
        let info = &self.vars[x.0 as usize];
        if info.zone == Zone::Outer {
            return info.name.clone();
        }
        let stem = if info.name == "_" { "x" } else { &info.name };
        let digits: String =
            x.0.to_string()
                .chars()
                .map(|d| char::from_u32('₀' as u32 + d.to_digit(10).unwrap_or(0)).unwrap_or('₀'))
                .collect();
        format!("{stem}{digits}")
    }

    fn antt_applied(&self, head: String, args: &[Rc<Term>]) -> String {
        if args.is_empty() {
            return head;
        }
        let args: Vec<String> = args.iter().map(|a| self.antt(a)).collect();
        format!("({head} {})", args.join(" "))
    }

    /// A constructor applied: an implicit field by its name.
    fn antt_con(&self, c: ConId, fields: &[String]) -> String {
        let info = &self.cons[c.0 as usize];
        if fields.is_empty() {
            return info.name.clone();
        }
        let fields: Vec<String> = fields
            .iter()
            .enumerate()
            .map(|(k, f)| {
                if info.implicit.get(k) == Some(&true) {
                    format!("{{{} = {f}}}", self.vars[info.fields[k].0 as usize].name)
                } else {
                    f.clone()
                }
            })
            .collect();
        format!("({} {})", info.name, fields.join(" "))
    }

    /// A case of an `elim … as`: the method's λs become the pattern's binders, each recursive field
    /// with its hypothesis. A method that is no λ over all that it takes (9.3 says that it is) is
    /// applied to names made here.
    fn antt_case(&self, sort: SortId, c: ConId, method: &Term) -> String {
        let info = &self.cons[c.0 as usize];
        let (mut body, mut extra, mut made) = (method, Vec::new(), 0);
        let mut binder = |body: &mut &Term| match *body {
            Term::Lam(x, inner) if extra.is_empty() => {
                let (x, inner): (&VarId, &Rc<Term>) = (x, inner);
                *body = inner;
                self.antt_name(*x)
            }
            _ => {
                made += 1;
                extra.push(format!("z·{}·{made}", info.name));
                extra[extra.len() - 1].clone()
            }
        };
        let mut fields = Vec::new();
        for z in &info.fields {
            let field = binder(&mut body);
            fields.push(if self.ends_in(self.vars[z.0 as usize].ty, sort) {
                format!("({field} → {})", binder(&mut body))
            } else {
                field
            });
        }
        // a path constructor's dimensions are the pattern's last names: the method is a `⟨ī⟩ t` under its fields
        if !info.dims.is_empty() {
            match body {
                Term::ExtLam(dims, inner) if extra.is_empty() && dims.len() == info.dims.len() => {
                    fields.extend(dims.iter().map(|i| self.antt_name(*i)));
                    body = inner;
                }
                _ => {
                    for _ in &info.dims {
                        made += 1;
                        extra.push(format!("z·{}·{made}", info.name));
                        fields.push(extra[extra.len() - 1].clone());
                    }
                }
            }
        }
        let pattern = self.antt_con(c, &fields);
        let pattern = pattern
            .trim_start_matches('(')
            .trim_end_matches(')')
            .to_owned();
        // (the brackets of a last `(t → h)` went with the pattern's own)
        let pattern = if fields.last().is_some_and(|f| f.ends_with(')')) {
            pattern + ")"
        } else {
            pattern
        };
        let body = self.antt(body);
        if extra.is_empty() {
            format!("{pattern} ↦ {body}")
        } else {
            format!("{pattern} ↦ ({body} {})", extra.join(" "))
        }
    }

    fn antt_face(&self, face: Face) -> String {
        self.show_face_by(face, &|x| self.antt_name(x))
    }

    fn antt_names(&self, xs: &[VarId]) -> String {
        let names: Vec<String> = xs.iter().map(|x| self.antt_name(*x)).collect();
        names.join(" ")
    }

    /// A value as surface text.
    pub fn antt_value(&self, v: Val) -> String {
        self.antt(&self.read_back(v))
    }

    /// A term as surface text.
    pub fn antt(&self, t: &Term) -> String {
        match t {
            Term::Var(x) => self.antt_name(*x),
            Term::Lam(x, body) => format!("(λ {}. {})", self.antt_name(*x), self.antt(body)),
            Term::Pi(x, dom, cod) => {
                format!(
                    "(({} : {}) → {})",
                    self.antt_name(*x),
                    self.antt(dom),
                    self.antt(cod)
                )
            }
            Term::App(f, args) => self.antt_applied(self.antt(f), args),
            Term::Elim {
                sort,
                motive,
                methods,
                scrutinee,
                ..
            } => {
                let cases: Vec<String> = self.data[sort.0 as usize]
                    .cons
                    .iter()
                    .zip(methods)
                    .map(|(c, m)| self.antt_case(*sort, *c, m))
                    .collect();
                format!(
                    "(elim {} as {} [ {} ])",
                    self.antt(scrutinee),
                    self.antt(motive),
                    cases.join(" | ")
                )
            }
            Term::J(JForm::J, parts) => self.antt_applied("J".to_owned(), parts),
            Term::J(JForm::JPrime, parts) => self.antt_applied("J'".to_owned(), parts),
            Term::Refl => "refl".to_owned(),
            Term::Data(s, args) => self.antt_applied(self.data[s.0 as usize].name.clone(), args),
            Term::Record(r, ps) => self.antt_applied(self.records[r.0 as usize].name.clone(), ps),
            Term::Con(c, _) if *c == prelude::REFL => "refl".to_owned(),
            Term::Con(c, fields) => {
                let fields: Vec<String> = fields.iter().map(|f| self.antt(f)).collect();
                self.antt_con(*c, &fields)
            }
            Term::Proj(p, k) => match (self.antt(p), &**p) {
                (of, Term::Var(_)) => format!("{of}.{k}"),
                (of, _) if of.starts_with('(') => format!("{of}.{k}"),
                (of, _) => format!("({of}).{k}"),
            },
            Term::Tuple(fields) if fields.is_empty() => "record {}".to_owned(),
            Term::Tuple(fields) => {
                let fields: Vec<String> = fields.iter().map(|f| self.antt(f)).collect();
                format!("({})", fields.join(" , "))
            }
            Term::Ascribe(ty, t) => format!("(the {} {})", self.antt(ty), self.antt(t)),
            Term::Universe(l) => format!("(Type {l})"),
            Term::Unit(l) => format!("(Unit {{{l}}})"),
            Term::Sigma(fields) => {
                let fields: Vec<String> = fields
                    .iter()
                    .map(|(x, ty)| format!("({} : {})", self.antt_name(*x), self.antt(ty)))
                    .collect();
                // the last field has no binder
                let last = fields.len() - 1;
                let mut fields = fields;
                if let Term::Sigma(raw) = t {
                    fields[last] = self.antt(&raw[last].1);
                }
                format!("({})", fields.join(" × "))
            }
            Term::Derived(s, prim) => {
                let sort = &self.data[s.0 as usize].name;
                match prim {
                    Prim::NoConfusion(l) => format!("{sort}.no_confusion {{{l}}}"),
                    Prim::Ap(c) => format!("{sort}.ap_{}", self.cons[c.0 as usize].name),
                    Prim::Below(l) => format!("{sort}.Below {{{l}}}"),
                    Prim::RecBelow(l) => format!("{sort}.rec_below {{{l}}}"),
                    Prim::BelowValue(l) => format!("{sort}.below {{{l}}}"),
                }
            }
            Term::Named(name) => name.to_string(),
            Term::Interval => "𝕀".to_owned(),
            Term::Dim(end) => u8::from(*end).to_string(),
            Term::Cofibrations => "𝔽".to_owned(),
            Term::Cof(face) => format!("({})", self.antt_face(*face)),
            Term::Proofs(face) => format!("[ {} ]", self.antt_face(*face)),
            Term::Ext(dims, family, faces) => {
                let rows: Vec<String> = (faces.iter())
                    .map(|(face, value)| {
                        format!("{} ↦ {}", self.antt_face(*face), self.antt(value))
                    })
                    .collect();
                format!(
                    "(({} : 𝕀) → {} [ {} ])",
                    self.antt_names(dims),
                    self.antt(family),
                    rows.join(" | ")
                )
            }
            Term::ExtLam(dims, body) => {
                format!("(λ {}. {})", self.antt_names(dims), self.antt(body))
            }
            Term::ExtApp(e, dims) => self.antt_applied(self.antt(e), dims),
            Term::Coe(r, s, i, line, t) => {
                let [r, s, line, t] = [r, s, line, t].map(|t| self.antt(t));
                format!("(coe {r} {s} ({}. {line}) {t})", self.antt_name(*i))
            }
            Term::Sub(ty, faces) => {
                let rows: Vec<String> = (faces.iter())
                    .map(|(face, value)| {
                        format!("{} ↦ {}", self.antt_face(*face), self.antt(value))
                    })
                    .collect();
                format!("({} [ {} ])", self.antt(ty), rows.join(" | "))
            }
            // (the surface text writes neither)
            Term::InS(t) | Term::OutS(t) => self.antt(t),
            // (a proof is never written)
            Term::Proof | Term::Pretype | Term::Meta(_) | Term::Body(_) => {
                format!("?{}", self.show_term(t).replace(' ', "·"))
            }
        }
    }
}
