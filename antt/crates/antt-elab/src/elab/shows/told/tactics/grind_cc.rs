// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What `grind` and `cc` hand over, where what is said turns on how it prints.

use super::{Fields, Maker};
use crate::elab::shows::Cx;
use crate::elab::shows::forms::cc::{self, Taken};
use crate::elab::shows::forms::grind::told;
use crate::elab::shows::kcx::*;
use crate::elab::shows::termmap::{map_nodes_of_a_graph, size_at_most};
use crate::m;
use crate::matter::{self, Datum, NamedItem, Part, ShownTerm};
use crate::message::{Parts, words};
use crate::report::NoteKind;
use crate::tactic::At;
use antt_terms::syntax::{Ix, Tm as K, TmId};

fn of<'f>(fields: &'f Fields, name: &str) -> &'f Part {
    fields
        .iter()
        .find(|it| it.0 == name)
        .map_or(&Part::Absent, |it| &it.1)
}

fn list(part: &Part) -> &[Part] {
    if let Part::List(all) = part { all } else { &[] }
}

fn row(part: &Part) -> &Fields {
    if let Part::Row(all) | Part::Form(_, all) = part {
        all
    } else {
        &[]
    }
}

fn number(part: &Part) -> usize {
    if let Part::Number(_, n) = part {
        *n as usize
    } else {
        0
    }
}

/// The pairs that a refusal gives: by rank, a value other than 0 first, those that are short or are to be kept at any length; twelve, or one more if that is all. If there is none, the first.
fn pairs_said(all: Vec<Option<told::TermAt>>, ranks: &[(u32, bool)]) -> Vec<told::TermAt> {
    let text = |it: &ShownTerm| {
        crate::message::Message::from(Parts::from(it.part()))
            .finding()
            .to_string()
    };
    let mut said = Vec::new();
    for (it, (rank, kept)) in all.iter().zip(ranks) {
        if let Some(it) = it
            && let value = text(&it.value)
            && (*kept || text(&it.term).len() + value.len() <= 200)
        {
            said.push(((*rank, value == "0"), it.clone()));
        }
    }
    // (all of them: the finding's wording names the first twelve, and `antt report` has every one)
    said.sort_by_key(|it| it.0);
    match said.is_empty() {
        true => all.into_iter().flatten().take(1).collect(),
        false => said.into_iter().map(|it| it.1).collect(),
    }
}

/// Whether neither side is cut.
fn are_whole(it: &cc::ShownSides) -> bool {
    let whole = |side: &ShownTerm| !matches!(side, ShownTerm::Clipped(term, _) if *side.print() != *ShownTerm::Term(term.clone()).print());
    whole(&it.left) && whole(&it.right)
}

fn both(it: &cc::ShownSides) -> Parts {
    m![it.left.part(), " ≡ ", it.right.part()]
}

/// Whether the print, literals and the author's own text aside, has no name that antt has made or that is out of reach.
fn can_be_written(it: &crate::message::Part) -> bool {
    use antt_text::show::Node::{Lit, Written};
    let crate::message::Part::Term(term) = it else {
        return false;
    };
    let rest = term
        .nodes()
        .fold(it.print().to_string(), |rest, node| match node {
            Lit(text) => rest.replace(&**text, ""),
            Written(text) => rest.replace(&**text, ""),
            _ => rest,
        });
    !rest.contains(['‹', '@'])
}

/// Whether two terms are written alike, binders' names aside.
pub(in super::super) fn alike(ts: &antt_terms::syntax::Terms, a: TmId, b: TmId) -> bool {
    let (mut work, mut left) = (vec![(a, b)], 4_000);
    while let Some((a, b)) = work.pop().filter(|_| left > 0) {
        let (x, y, own) = (ts.children(a), ts.children(b), |t| {
            let mut h = std::hash::DefaultHasher::new();
            antt_text::readback::hash_the_node(ts, t, &mut h);
            std::hash::Hasher::finish(&h)
        });
        let blanks_differ = matches!((ts.get(a), ts.get(b)), (K::Meta(m), K::Meta(n)) if m != n);
        if x.len() != y.len() || own(a) != own(b) || blanks_differ {
            return false;
        }
        work.extend(x.into_iter().zip(y));
        left -= 1;
    }
    left > 0
}

impl<'a, 'g, 'v> Maker<'_, '_, 'a, 'g, 'v> {
    /// What `work` gives with a handle at `cx`.
    pub(super) fn at<T>(
        &mut self,
        cx: &Cx,
        work: impl FnOnce(&mut crate::elab::shows::tactic::Here<'_, 'a>, &mut Reader<'_, '_>) -> T,
    ) -> T {
        let st = &mut *self.t.st;
        let (done, unnamed, printed) =
            crate::elab::shows::tactic::showing_at(self.t.el, cx, |on| work(on, st));
        if cx.k.lvl() == self.cx.k.lvl() {
            self.unnamed.extend(unnamed);
        }
        self.printed.append(printed);
        done
    }

    fn begun(&mut self, part: &Part, most: u32) -> Option<ShownTerm> {
        let (cx, t) = self.placed(part)?;
        Some(self.at(&cx, |on, st| on.begun_tm(st, t, most)))
    }

    pub(super) fn pair(&mut self, it: &Part) -> Option<told::TermAt> {
        let [term, value] = ["term", "value"]
            .map(|side| Some(self.begun(of(row(it), side), 400)?.in_a_list_of_values()));
        Some(told::TermAt {
            term: term?,
            value: value?,
        })
    }

    pub(super) fn fails_at(&mut self, part: &Part) -> Option<told::FailsAt> {
        let (fields, all) = (row(part), list(of(row(part), "values")));
        let ranks = Vec::from_iter(all.iter().map(|it| {
            (
                number(of(row(it), "rank")) as u32,
                *of(row(it), "kept") == Part::Flag(true),
            )
        }));
        let values = pairs_said(all.iter().map(|it| self.pair(it)).collect(), &ranks);
        Some(told::FailsAt {
            tactic: matter::field(fields, "tactic", self)?,
            part: self.begun(of(fields, "part"), 400),
            more: number(of(fields, "more")) + all.len() - values.len(),
            values,
            shut: matter::field(fields, "shut", self)?,
        })
    }

    pub(super) fn searched_in_vain(&mut self, part: &Part) {
        let (at, Some(shown), Some((cx, t))) = (
            At(self.at),
            self.term(of(row(part), "shown")),
            self.placed(of(row(part), "searched")),
        ) else {
            return;
        };
        let v = cx.k.eval(self.t.st, t);
        self.at(&cx, |on, st| {
            on.searched_in_vain(st, (&v, t), &shown.part(), at)
        });
    }

    pub(super) fn sides(&mut self, part: &Part) -> Option<cc::ShownSides> {
        let [left, right] =
            ["left", "right"].map(|side| Some(self.begun(of(row(part), side), 60)?.plain()));
        Some(cc::ShownSides {
            left: left?,
            right: right?,
        })
    }

    /// The one name by which the text can write the variable.
    fn written_name(&mut self, part: &Part) -> Option<NamedItem> {
        let (cx, t) = self.placed(part)?;
        let (K::Var(x), ts) = (self.t.el.terms().get(t), self.t.el.terms()) else {
            return None;
        };
        let level = (cx.k.lvl().0 - 1 - x.0) as usize;
        self.at(&cx, |on, st| {
            Some(on.binder_named(ts.name(on.written_names(st).get(level)?.as_ref()?)))
        })
    }

    fn taken(&mut self, part: &Part) -> Option<Taken> {
        let (form, fields) = matter::form_of(part)?;
        Some(match form {
            "Hypothesis" => match self.written_name(of(fields, "name")) {
                name @ Some(_) => Taken::Hypothesis { name },
                None => Taken::Unnamed {
                    sides: self.sides(of(fields, "sides"))?,
                },
            },
            "Field" => Taken::Field {
                field: self.begun(of(fields, "field"), 120)?.plain(),
            },
            "Instance" => Taken::Instance {
                instance: self.begun(of(fields, "instance"), 120)?.plain(),
            },
            _ => Taken::of_part(part, self)?,
        })
    }

    pub(super) fn sides_apart(&mut self, part: &Part) -> Option<cc::SidesApart> {
        let fields = row(part);
        let ((cx, a), (_, b)) = (
            self.placed(of(fields, "left"))?,
            self.placed(of(fields, "right"))?,
        );
        let (a, b) = (cx.k.eval(self.t.st, a), cx.k.eval(self.t.st, b));
        let [left, right] = self.at(&cx, |on, st| on.shown_two(st, &a, &b));
        let whole = |it: &Taken| !matches!(it, Taken::ByALaw { sides, .. } if !are_whole(sides));
        let taken = list(of(fields, "taken"))
            .iter()
            .filter_map(|it| self.taken(it))
            .filter(whole)
            .take(24)
            .collect();
        let mut not_concluded: Vec<cc::NotConcluded> =
            matter::field(fields, "not_concluded", self)?;
        not_concluded.retain(|it| !matches!(it, cc::NotConcluded::FieldDependsOnAnEarlierOne { field, .. } if !are_whole(field)));
        Some(cc::SidesApart {
            left,
            right,
            bounds_met: matter::field(fields, "bounds_met", self)?,
            literals: matter::field(fields, "literals", self)?,
            taken,
            taken_in_all: number(of(fields, "taken_in_all")),
            more_instances_fitted: matter::field(fields, "more_instances_fitted", self)?,
            instances_at_most: number(of(fields, "instances_at_most")),
            fields: matter::field(fields, "fields", self)?,
            not_concluded,
            not_concluded_in_all: number(of(fields, "not_concluded_in_all")),
        })
    }

    /// An equation as a proof's steps name it.
    fn written(&mut self, part: &Part) -> Parts {
        let written = match self.taken(part) {
            Some(Taken::Entry { entry }) => entry.text().map(|it| it.to_string().into()),
            Some(Taken::Hypothesis { name: Some(name) }) => Some(name.spelled().to_string().into()),
            Some(Taken::Field { field: term } | Taken::Instance { instance: term }) => {
                Some(term.part().into())
            }
            Some(Taken::InstanceNotCopied { entry, sides }) => Some(m![
                entry.text().unwrap_or("…").to_string(),
                " : ",
                both(&sides)
            ]),
            Some(Taken::ByALaw { sides, .. }) => Some(both(&sides)),
            _ => None,
        };
        written.unwrap_or_else(|| "(a hypothesis)".into())
    }

    fn steps(&mut self, steps: &Part, equations: &[Part]) -> Parts {
        let step = |it: &Part| {
            let mut names = Vec::<Parts>::new();
            for e in list(of(row(it), "by")) {
                let (name, reads) = (self.written(&equations[number(e)]), |it: &Parts| {
                    crate::message::antt_syntax::parts(it.as_slice())
                });
                if !names.iter().any(|had| reads(had) == reads(&name)) {
                    names.push(name);
                }
            }
            let names = Parts::joined(names, " with ");
            if *of(row(it), "forward") == Part::Flag(true) {
                names
            } else {
                m!["← ", names]
            }
        };
        let told = Vec::from_iter(list(steps).iter().map(step));
        match told.len() {
            0 => Parts::from("by computation alone"),
            n => m![format!("by {n} step(s): "), Parts::joined(told, ", ")],
        }
    }

    /// By which steps a proof of `cc` went, and why the equations hold that laws gave.
    pub(super) fn went_by(&mut self, part: &Part) -> Parts {
        let equations = list(of(row(part), "equations"));
        let (went, laws) = (
            self.steps(of(row(part), "steps"), equations),
            Vec::from_iter(
                equations
                    .iter()
                    .rev()
                    .filter(|it| matches!(it, Part::Form(form, _) if form == "ByALaw")),
            ),
        );
        let since = |it: &&Part| match self.taken(it) {
            Some(Taken::ByALaw { sides, law, from }) => {
                let its = self.steps(of(row(it), "went_by"), equations);
                m![
                    both(&sides),
                    " holds since ",
                    law.in_words(),
                    " and `",
                    both(&from),
                    "` holds ",
                    its
                ]
            }
            _ => Parts::default(),
        };
        let told = Vec::from_iter(laws.iter().take(6).map(since));
        let more = match laws.len().saturating_sub(6) {
            0 => String::new(),
            more => format!("; and {more} more hold by the laws of constructors"),
        };
        if told.is_empty() {
            went
        } else {
            m![went, ", where ", Parts::joined(told, "; "), more]
        }
    }

    pub(super) fn went_by_in_a_note(&mut self, part: &Part) -> String {
        let whole = Vec::from_iter(
            self.went_by(part)
                .as_slice()
                .iter()
                .map(|part| part.with_whole_paths()),
        );
        crate::message::antt_syntax::parts(&whole)
    }

    /// The hover of a call of `cc`.
    pub(super) fn went(&mut self, fields: &Fields) -> String {
        let what = |bound: &str| match bound {
            "OneForm" => {
                "a form of a term or a type took more than 50,000 steps to read, and was left out"
            }
            "ALaterType" => {
                "after two such types, another took more than 10,000 steps to read, and was left out"
            }
            "FormsInBetween" => {
                "a term's definitions were not opened one at a time, or not to the end, since that had taken its 550,000 steps"
            }
            "NormalForms" => {
                "a term was not computed to its normal form, since that had taken its 1,000,000 steps"
            }
            "ConstructorsPutIn" => {
                "putting the constructors that the equations give into the terms was broken off, since that had taken its 250,000 steps"
            }
            "KernelsLook" => {
                "a term so written was not looked at by the kernel, and so not computed, since that had taken its 1,000,000 steps"
            }
            "Sides" => {
                "a side of the goal or of an equation was not computed to its normal form, since computing the sides had taken its 500,000 steps"
            }
            _ => {
                "the use of the laws of constructors was broken off, since that had taken its 250,000 steps"
            }
        };
        let met = |it: &Part| {
            format!(
                "{} time(s) {}",
                number(of(row(it), "times")),
                what(matter::form_of(of(row(it), "bound")).map_or("", |it| it.0))
            )
        };
        let met = Vec::from_iter(list(of(fields, "bounds_met")).iter().map(met)).join("; ");
        let went = self.went_by_in_a_note(of(fields, "went_by"));
        format!(
            "`cc` went {went}{}{met}",
            if met.is_empty() {
                ""
            } else {
                ". Not all was computed: "
            }
        )
    }

    /// The note of a probe of `grind`.
    pub(super) fn used(&mut self, fields: &Fields) {
        let (Some((cx, _)), ts, at) = (
            self.placed(of(fields, "under")),
            self.t.el.terms(),
            At(self.at),
        ) else {
            return;
        };
        let j = cx.k.lvl().0 - self.cx.k.lvl().0;
        // (a leaf stands for an entry that the author wrote; one that is applied further is printed, since the print knows which arguments are implicit)
        let mut texts = Vec::new();
        for it in list(of(fields, "texts")) {
            if let (Part::Text(text), Some((_, t))) =
                (of(row(it), "text"), self.placed(of(row(it), "term")))
            {
                texts.push((
                    t,
                    ts.add(K::I0),
                    self.t.el.as_written(self.t.back.nodes[text.ix()].1),
                ));
            }
        }
        // (a λ states no type, so its own is written beside it)
        let typed = list(of(fields, "entries"))
            .iter()
            .zip(list(of(fields, "types")));
        let entries = Vec::from_iter(
            typed.filter_map(|(it, ty)| Some((self.placed(it)?.1, self.placed(ty)))),
        );
        let word = |name| {
            if let Part::Word(it) = of(fields, name) {
                &**it
            } else {
                ""
            }
        };
        let (mut more, mut left, mut shown) =
            (number(of(fields, "unwritten")), 2_000, Vec::<Parts>::new());
        let only = *of(fields, "only") == Part::Flag(true);
        self.at(&cx, |on, st| {
            let (all, mut plain) = (entries.len(), Some(Vec::new()));
            for ((t, ty), is_plain) in entries.into_iter().zip(list(of(fields, "plain"))) {
                // (the call stands under the premises that come before its last term)
                let bodies = std::iter::successors(ty.as_ref().map(|_| t), |t| if let K::Lam(_, body) = ts.get(*t) { Some(body) } else { None });
                let front = bodies.skip(1).count() as u32;
                let there = Vec::from_iter(texts.iter().map(|it| crate::elab::termmap::shifted(ts, it.0, 0, front)));
                let marked = |u, whole| {
                    let fits = |(it, there): &(&(TmId, TmId, String), &TmId)| if whole { alike(ts, it.0, u) } else { !it.2.contains(' ') && alike(ts, **there, u) };
                    texts.iter().zip(&there).find(fits).map(|it| it.0.1)
                };
                let heads = |st: &mut Reader<'_, '_>, fields| {
                    map_nodes_of_a_graph(ts, st, t, false, &mut |_, under, u| (under == front && (fields || !matches!(ts.get(u), K::Proj(..)))).then(|| marked(u, false))?)
                };
                let written = marked(t, true).unwrap_or_else(|| {
                    let printed = heads(st, false);
                    let named = size_at_most(ts, printed, left).and_then(|_| on.show_tm_if_named(st, printed, cx.k.lvl().0 - j));
                    if named.is_some() { printed } else { heads(st, true) }
                });
                let written = ty.filter(|_| matches!(ts.get(written), K::Lam(..))).map_or(written, |ty| ts.add(K::The(ty.1, written)));
                let named = size_at_most(ts, written, left).inspect(|nodes| left -= nodes).and_then(|_| on.show_tm_if_named(st, written, cx.k.lvl().0 - j));
                let part = named.and_then(|_| {
                    let here = on.what_the_text_writes(st, written);
                    on.show_tm_with_texts(st, (written, &here), None, texts.iter().map(|it| (it.1, it.2.as_str().into())).collect())
                });
                let part = part.filter(can_be_written).map(Parts::from);
                if *is_plain == Part::Flag(true) {
                    plain = plain.zip(part.clone()).map(|(all, it)| [all, vec![it]].concat());
                }
                shown.extend(part);
            }
            // (without the entries that name what no text can write)
            let whole = word("came_to") == "proved" && shown.len() == all;
            let plain = plain.filter(|_| !whole && word("without") == "proved");
            let proved = whole || plain.is_some();
            shown = plain.unwrap_or(shown);
            let bound = Vec::from_iter((0..j).rev().map(|i| Parts::from(on.show_tm(st, ts.add(K::Var(Ix(i)))))));
            let names = Parts::joined(bound.clone(), " ");
            let said = if proved {
                let ground = on.spelled(crate::session::PRIM_MODULE_NAME, "grind_qf") + if only { " only" } else { "" };
                shown.extend(bound.into_iter().filter(|_| only));
                let call = if shown.is_empty() { m![words(ground)] } else { m![words(format!("{ground} (")), Parts::joined(shown, ", "), words(")")] };
                let binders = if j > 0 { m![words("λ "), names, words(". ")] } else { Parts::default() };
                let steps = if let Part::Number(_, n) = of(fields, "steps") { format!(" steps {n}") } else { String::new() };
                m![words("`"), binders, call, words(steps), words("` in place of this call (in parentheses, if it is an argument) proves the same goal, with no search for lemmas")]
            } else {
                more += all - shown.len() + shown.len().saturating_sub(24);
                shown.truncate(24);
                let mut said = m![words(match word("without") {
                    "at-a-limit" => "no call of `grind_qf` to offer: in the short try that antt makes from what can be written here, it stops at a limit",
                    "proved" => "no call of `grind_qf` to offer: antt cannot write here all that it would list",
                    "not-tried" => "no call of `grind_qf` to offer: antt has not tried one, because `grind` found this proof in its last round of search",
                    _ => "no call of `grind_qf` to offer: in the short try that antt makes, it does not prove the goal from what can be written here",
                })];
                if !shown.is_empty() {
                    said.push(m![words(". `grind` used `"), Parts::joined(shown, "`, `"), words("`")]);
                    if j > 0 {
                        said.push(m![words(", under `λ "), names, words("`")]);
                    }
                }
                if more > 0 {
                    said.push(words(format!(". Instances that are not shown: {more}")));
                }
                said
            };
            on.note_in_a_probe(at, said);
        });
    }

    /// The notes of these two. False: it is none of theirs.
    pub(super) fn note_of_grind_or_cc(&mut self, code: &str, fields: &Fields) -> bool {
        match code {
            "grind-used" => self.used(fields),
            "grind-used-stopped" => self.note(NoteKind::Tactic, "antt could not finish looking for a call of `grind_qf` that proves this goal, so it offers none".into()),
            "grind-as-grind-qf" => self.note(NoteKind::Tactic, "`grind` didn't find a value for a field of the goal, so it ran again as `grind_qf`, which may have made up a value or an error. Write the values and the side of each sum, as in `(v, grind L, inl (grind L))`".into()),
            "cc-took-no-step-by" => {
                let mut idle = Vec::from_iter(list(of(fields, "entries")).iter().map(|it| format!("`{}`", self.said(it))));
                idle.dedup();
                let text = format!("`cc` took no step by {}. Such an entry may still be needed: the proof can pass through the terms in its sides. Check again after removing it", idle.join(", "));
                self.note(NoteKind::TacticIdleEntry, text);
            }
            "cc-others-read-the-proof" => {
                let place = match *of(fields, "signature") == Part::Flag(true) {
                    true => "a signature (or in a `data` or `record` declaration, which is all signature)",
                    false => "the body of an `abbrev`, with which others compute wherever it unfolds",
                };
                let went = self.went_by_in_a_note(of(fields, "went_by"));
                self.note(NoteKind::TacticReadByOthers, format!("`cc` stands in {place}, so the proof that it found is part of what others read. It went {went}"));
            }
            _ => return false,
        }
        true
    }
}

/// What they were deciding, and what is told about that.
pub(super) fn doing(code: &str) -> Option<[&'static str; 2]> {
    Some(match code {
        "grind-deciding" => [
            "whether the goal follows from the hypotheses and the listed lemmas (`grind`)",
            "`grind` brings the type of each hypothesis in reach to its head form. Prove a part of the goal as a lemma of its own, with fewer hypotheses in reach, or list those that the call needs after `only`",
        ],
        "grind-qf-deciding" => [
            "whether the goal follows from the hypotheses and the listed facts (`grind_qf`)",
            "`grind_qf` brings the type of each hypothesis in reach to its head form. Prove a part of the goal as a lemma of its own, with fewer hypotheses in reach, or list those that the call needs after `only`",
        ],
        "grind-deciding-for-a-search" => [
            "whether the goal follows by `grind`, which `search` asks since the list holds `arith`",
            "`grind` brings the type of each hypothesis in reach to its head form. Take `arith` out of the list if the search needs no arithmetic, list the hypotheses that it needs after `only`, or prove the goal as a lemma of its own, with fewer hypotheses in reach",
        ],
        _ => return None,
    })
}

/// What they add to a refusal.
pub(super) fn advice(code: &str) -> Option<&'static str> {
    Some(match code {
        "grind-a-truncation-is-shut" => {
            "it opens a truncated hypothesis `h` only if `hlevel` proves that the goal is a proposition, so list a lemma that ends in `IsProp`, or write `∥∥₁_rec (hlevel L) {who} h`"
        }
        "grind-proofs-keep-two-apart" => {
            "two terms differ in what may be proofs, so list a lemma that says those proofs' type is a proposition, as `le_prop` does of `≤`"
        }
        "grind-a-statement-is-deep" => {
            "a type nests over 64 deep and was not read: if it is a statement, state it in halves"
        }
        "grind-a-side-is-data" => {
            "it does not choose a side of a sum if one side is data, so write the constructor of the side that you mean around the call, as in `inr grind` for the right side"
        }
        "grind-level-left-open" => {
            "`{entry}` leaves a level open, which is 0 unless a matching term shows the level. For another, write it, as in `lemma {{1}}`"
        }
        "grind-qf-level-left-open" => {
            "`{entry}` leaves a level open, and was taken at 0. For another, write it, as in `lemma {{1}}`"
        }
        _ => return None,
    })
}
