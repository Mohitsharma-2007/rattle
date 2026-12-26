// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What a term has at each position of a λ or an application, from antt's parser alone.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use antt_elab::cst::Cst;
use antt_elab::cst::Decl;
use antt_elab::cst::Expr;
use antt_elab::cst::ExprId;
use antt_elab::cst::Item;
use antt_elab::cst::LamBinder;
use antt_elab::cst::LetLhs;
use antt_elab::cst::RecField;
use antt_elab::cst::Stmt;
use antt_elab::layout::layout;
use antt_elab::parse::parse;
use antt_elab::token::TokIx;
use antt_elab::token::Tokens;
use antt_elab::token::lex;
use antt_terms::StackBudget;

use crate::outline::Names;
use crate::product::as_file;
use crate::product::may_spell;
use crate::stacks::on_large_stack;
use crate::term::Snippet;

/// The binders of a term that is one λ. A pattern or an implicit binder has the empty name, and any
/// other term has no binders.
pub fn binders(text: &str) -> Names {
    let file = as_file(text);
    on_large_stack(move |stack| {
        Names(read_binders(&file, stack).unwrap_or_default())
    })
}

/// For each use of the name `head`, the text of its argument at `index`, which is empty if it has none.
/// `a.m.f` counts as a use of `m.f`, but not of `f`. A term that doesn't parse has no uses.
/// The head `.f` stands for each name whose last part is `f`, wherever it is, and a term that doesn't
/// parse has one. A use then gives that name first, then `↦` if it ends a case's pattern or an item of
/// a tuple there. The head `f.` likewise stands for `f` and each name like `f.a` or `f-a`.
pub fn arguments(text: &str, head: &str, index: usize) -> Names {
    // This only saves parsing.
    if outer_part(head).is_none() && !may_spell(text, head) {
        return Names(Vec::new());
    }

    let (file, head) = (as_file(text), head.to_string());
    on_large_stack(move |stack| {
        let unread = || match outer_part(&head) {
            Some(part) => vec![part.to_string(), String::new(), String::new()],
            None => Vec::new(),
        };
        Names(read_arguments(&file, &head, index, stack).unwrap_or_else(unread))
    })
}

/// The `f` of `.f` or `f.`.
fn outer_part(head: &str) -> Option<&str> {
    head.strip_prefix('.').or(head.strip_suffix('.'))
}

/// Whether one of the term's patterns has a `$name`, which it would then bind afresh: the left side of a
/// case, or a tuple's or a record's pattern in a `let`, a λ or a `do`. A binder that is only a name is no
/// pattern. A term that doesn't parse may have one.
pub(crate) fn has_dollar_pattern(snippet: &Snippet, stack: StackBudget) -> bool {
    // This only saves parsing: a case has an arrow, a tuple a comma, and a record's pattern its keyword.
    let marks = ["↦", ",", "record"];
    let may_have =
        snippet.text.contains('$') && marks.iter().any(|mark| snippet.text.contains(mark));
    may_have && read_dollar_pattern(snippet, stack).unwrap_or(true)
}

fn read_dollar_pattern(snippet: &Snippet, stack: StackBudget) -> Option<bool> {
    let file = as_file(&(" ".repeat(snippet.column as usize) + &snippet.text));
    let tokens = layout(&file, lex(&file).ok()?).ok()?;
    let tree = parse(&file, &tokens, stack).ok()?;

    let patterns = patterns_in(&tree).into_iter().chain(taken_apart_in(&tree));
    let in_patterns = patterns.flatten();
    let mut words = in_patterns.map(|it| tokens.text(&file, TokIx(it)));
    Some(words.any(|word| word.len() > 1 && word.starts_with('$')))
}

fn read_binders(file: &str, stack: StackBudget) -> Option<Vec<String>> {
    let tokens = layout(file, lex(file).ok()?).ok()?;
    let tree = parse(file, &tokens, stack).ok()?;
    let spelling = |token: &TokIx| tokens.text(file, *token);

    let Decl::Def { body, .. } = tree.decl(*tree.file.first()?) else {
        return None;
    };
    let mut term = tree.expr(*body);
    while let Expr::Seq(items) = term
        && let [Item::Paren { inner, .. } | Item::Tail(inner)] = &items[..]
    {
        term = tree.expr(*inner);
    }

    let Expr::Lam { binders, .. } = term else {
        return None;
    };
    let names = binders.iter().flat_map(|binder| match binder {
        LamBinder::Name(name) | LamBinder::Underscore(name) => vec![spelling(name)],
        LamBinder::Typed(typed) => typed.names.iter().map(spelling).collect(),
        _ => vec![""],
    });
    Some(names.map(String::from).collect())
}

/// Whether an item may be an operator that ends an application, like `Reader::may_be_operator`.
fn may_be_operator(tokens: &Tokens, file: &str, item: &Item) -> bool {
    match item {
        Item::Name(name) | Item::QName(name) => {
            let last = tokens.text(file, *name).rsplit('.').next().unwrap_or("");
            !last.starts_with(|it: char| it.is_alphanumeric() || matches!(it, '_' | '$'))
                && !["⊤", "⊥", "[]"].contains(&last)
        }
        _ => matches!(
            item,
            Item::Times(_) | Item::SigmaBinder { .. } | Item::Sys(_)
        ),
    }
}

fn read_arguments(file: &str, head: &str, index: usize, stack: StackBudget) -> Option<Vec<String>> {
    let tokens = layout(file, lex(file).ok()?).ok()?;
    let tree = parse(file, &tokens, stack).ok()?;
    let span = |token: TokIx| Some(tokens.toks.get(token.0 as usize)?.span);

    // Anything but a name keeps its column, so that its lines still line up.
    let text_of = |atom: &[Item]| {
        if let [Item::Name(name) | Item::Underscore(name)] = atom {
            return Some(tokens.text(file, *name).to_string());
        }
        let first = tree.item_toks(atom.first()?).0;
        let last = tree.item_toks(atom.last()?).1;
        let (before, text) = file
            .get(..span(last)?.end as usize)?
            .split_at_checked(span(first)?.start as usize)?;
        let column = before.chars().rev().take_while(|it| *it != '\n').count();
        Some(" ".repeat(column) + text)
    };

    let (part, longer) = (outer_part(head), format!(".{head}"));
    let is_head = |name: &str| match part {
        Some(first) if head.ends_with('.') => name.split(['.', '-']).next() == Some(first),
        Some(last) => name == last || name.ends_with(head),
        None => name == head || head.contains('.') && name.ends_with(&longer),
    };

    let patterns = patterns_in(&tree);
    let ends_a_pattern = |first: TokIx, last: TokIx| {
        let around = patterns.iter().find(|it| it.contains(&first.0));
        around.is_some_and(|pattern| {
            let mut after = (last.0 + 1..=*pattern.end()).map(|it| tokens.text(file, TokIx(it)));
            after.find(|it| *it != ")").is_none_or(|it| it == ",")
        })
    };

    // The term is read as a definition body; its synthetic definition name is not a use in the term.
    let own = match tree.file.first().map(|it| tree.decl(*it)) {
        Some(Decl::Def { lhs, .. }) => Some(tree.expr_toks(*lhs).0.0),
        _ => None,
    };

    let (mut found, mut heads) = (Vec::new(), BTreeSet::new());
    for expr in tree.exprs() {
        let Expr::Seq(items) = expr else { continue };
        if own.is_some() && items.first().map(|it| tree.item_toks(it).0.0) == own {
            continue;
        }
        let Some(end) = items.last().map(|it| tree.item_toks(it).1) else {
            continue;
        };

        // Keep postfix projections with their atom, as in Parsed. `f {l}` gives a
        // level, and no argument.
        let mut rest = items
            .chunk_by(|_, next| matches!(next, Item::Proj(_)))
            .filter(|atom| !matches!(atom, [Item::Levels { .. }]));
        while let Some(atom) = rest.next() {
            if let [Item::Name(name) | Item::QName(name)] = atom
                && is_head(tokens.text(file, *name))
            {
                heads.insert(name.0);
                if part.is_some() {
                    let mark = if ends_a_pattern(*name, end) { "↦" } else { "" };
                    found.extend([tokens.text(file, *name), mark].map(String::from));
                }
                // Both sides of an operator share one sequence, but the application ends there.
                found.push(
                    rest.clone()
                        .take_while(|atom| !matches!(atom, [item] if may_be_operator(&tokens, file, item)))
                        .nth(index)
                        .and_then(text_of)
                        .unwrap_or_default(),
                );
            }
        }
    }

    let all = 0..tokens.toks.len() as u32;
    let elsewhere = all.filter(|it| part.is_some() && !heads.contains(it) && Some(*it) != own);
    for name in elsewhere.map(|it| tokens.text(file, TokIx(it))) {
        if is_head(name) {
            found.extend([name, "", ""].map(String::from));
        }
    }
    Some(found)
}

/// The tokens of each case's left side.
fn patterns_in(tree: &Cst) -> Vec<RangeInclusive<u32>> {
    let mut found = Vec::new();
    for expr in tree.exprs() {
        let Expr::Seq(items) = expr else { continue };
        for item in items.iter() {
            if let Item::Elim { cases, .. } = item {
                let sides = cases.cases.iter().map(|it| tree.expr_toks(it.lhs));
                found.extend(sides.map(|(first, last)| first.0..=last.0));
            }
        }
    }
    found
}

/// The tokens of each part of a tuple's or a record's pattern in a `let`, a λ or a `do`.
fn taken_apart_in(tree: &Cst) -> Vec<RangeInclusive<u32>> {
    let mut parts = Vec::new();
    for expr in tree.exprs() {
        match expr {
            Expr::Lam { binders, .. } => parts.extend(binders.iter().flat_map(parts_of_binder)),
            Expr::Let { lhs, .. } => parts.extend(parts_of_let(lhs)),
            Expr::Do(block) => parts.extend(block.items.iter().flat_map(|it| match it {
                Stmt::Bind { binder, .. } => parts_of_binder(binder),
                Stmt::Let { lhs, .. } => parts_of_let(lhs),
                Stmt::Expr(_) => Vec::new(),
            })),
            _ => {}
        }
    }

    let tokens = parts.into_iter().map(|it| tree.expr_toks(it));
    tokens.map(|(first, last)| first.0..=last.0).collect()
}

/// The parts of a binder's pattern, without its type, which may use a `$name`.
fn parts_of_binder(binder: &LamBinder) -> Vec<ExprId> {
    match binder {
        LamBinder::Tuple { elems, .. } => elems.clone(),
        LamBinder::Record { fields, .. } => values_of(fields),
        LamBinder::Annotated { pat, .. } => pat.parts().collect(),
        LamBinder::Name(_)
        | LamBinder::Underscore(_)
        | LamBinder::Implicit { .. }
        | LamBinder::Typed(_) => Vec::new(),
    }
}

fn parts_of_let(lhs: &LetLhs) -> Vec<ExprId> {
    match lhs {
        LetLhs::Tuple { elems, .. } => elems.clone(),
        LetLhs::Record { fields, .. } => values_of(fields),
        LetLhs::Name(_) | LetLhs::Instance(_) => Vec::new(),
    }
}

fn values_of(fields: &[RecField]) -> Vec<ExprId> {
    fields.iter().map(|it| it.val).collect()
}
