// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The form of a term, from antt's parser alone.

use std::ops::Range;

use antt_elab::cst::Cst;
use antt_elab::cst::Decl;
use antt_elab::cst::Expr;
use antt_elab::cst::ExprId;
use antt_elab::cst::Item;
use antt_elab::cst::LamBinder;
use antt_elab::layout::layout;
use antt_elab::parse::parse;
use antt_elab::token::ESCAPE_OPEN;
use antt_elab::token::TokIx;
use antt_elab::token::lex;
use antt_terms::StackBudget;

use crate::stacks::on_large_stack;

const PREFIX: &str = "it =\n ";

/// antt's parser reads only files, so a term is read as a definition's body. Each line gains a space,
/// since one at column 0 would start another definition.
pub(crate) fn as_file(term: &str) -> String {
    format!("{PREFIX}{}", term.replace('\n', "\n "))
}

/// Whether a name in the term may have this in it. One with an escape isn't spelled as it is written.
pub(crate) fn may_spell(term: &str, part: &str) -> bool {
    term.contains(part) || term.contains(ESCAPE_OPEN)
}

/// Where in the term an offset in that file is.
fn in_term(file: &str, offset: u32) -> usize {
    let before = file.bytes().take(offset as usize).skip(PREFIX.len());
    before.filter(|byte| *byte != b'\n').count()
}

/// The parts of `λ variable. A × B × ..`. The body is split at each outermost `×`, whatever
/// other operators it has. A text of another form has no factors.
#[derive(Default)]
pub struct Product {
    variable: String,
    factors: Vec<Factor>,
}

struct Factor {
    /// The name that it starts with, or else empty.
    head: String,
    bytes: Range<usize>,
}

impl Product {
    pub fn new(text: &str) -> Product {
        let file = as_file(text);
        on_large_stack(move |stack| read(&file, stack).unwrap_or_default())
    }

    pub fn variable(&self) -> &str {
        &self.variable
    }

    pub fn count(&self) -> usize {
        self.factors.len()
    }

    pub fn head(&self, index: usize) -> &str {
        &self.factors[index].head
    }

    pub fn start(&self, index: usize) -> usize {
        self.factors[index].bytes.start
    }

    pub fn end(&self, index: usize) -> usize {
        self.factors[index].bytes.end
    }
}

/// Whether some λ in a term has this name at any other position among its binders. A λ that is the
/// whole body of another goes on from its positions, since `λ a. λ b. t` is `λ a b. t`. It skips
/// tuple, record and implicit binders. It reads the text as a snippet at column 0, and finds no
/// binders if that doesn't parse.
pub fn binds_elsewhere(text: &str, name: &str, position: usize) -> bool {
    // This only saves parsing. A pattern counts as `_`.
    if name != "_" && !may_spell(text, name) {
        return false;
    }

    let file = as_file(text);
    let name = name.to_string();

    on_large_stack(move |stack| {
        let binders = lambda_binders(&file, stack).unwrap_or_default();
        binders
            .iter()
            .any(|(at, bound)| *bound == name && *at != position)
    })
}

/// Each name that a λ binds, with its position there.
fn lambda_binders(file: &str, stack: StackBudget) -> Option<Vec<(usize, String)>> {
    let tokens = layout(file, lex(file).ok()?).ok()?;
    let tree = parse(file, &tokens, stack).ok()?;
    let spelling = |token: &TokIx| tokens.text(file, *token);

    let mut found = Vec::new();
    // The position of each λ's first binder. Parents come after their children, so in reverse order
    // an outer λ is met before its body.
    let mut starts = vec![0; tree.exprs().len()];
    for (index, expr) in tree.exprs().iter().enumerate().rev() {
        if let Expr::Lam { binders, body, .. } = expr {
            let names = binders.iter().flat_map(|binder| match binder {
                LamBinder::Name(name) => vec![spelling(name)],
                LamBinder::Typed(typed) => typed.names.iter().map(spelling).collect(),
                _ => vec!["_"],
            });

            let mut position = starts[index];
            for name in names {
                found.push((position, name.to_string()));
                position += 1;
            }
            starts[without_parentheses(&tree, *body).0 as usize] = position;
        }
    }
    Some(found)
}

fn without_parentheses(tree: &Cst, mut expr: ExprId) -> ExprId {
    while let Expr::Seq(items) = tree.expr(expr)
        && let [Item::Paren { inner, .. }] = items.as_slice()
    {
        expr = *inner;
    }
    expr
}

fn read(file: &str, stack: StackBudget) -> Option<Product> {
    let tokens = layout(file, lex(file).ok()?).ok()?;
    let tree = parse(file, &tokens, stack).ok()?;
    let span = |token: TokIx| tokens.toks[token.0 as usize].span;

    let [only] = tree.file[..] else {
        return None;
    };
    let Decl::Def { body, wh: None, .. } = tree.decl(only) else {
        return None;
    };
    let Expr::Lam { binders, body, .. } = tree.expr(*body) else {
        return None;
    };
    let ([LamBinder::Name(variable)], Expr::Seq(items)) = (binders.as_slice(), tree.expr(*body))
    else {
        return None;
    };

    // A later factor could mention such a binder.
    if items
        .iter()
        .any(|item| matches!(item, Item::SigmaBinder { .. }))
    {
        return None;
    }

    let mut factors = Vec::new();
    for items in items.split(|item| matches!(item, Item::Times(_))) {
        let (first, last) = (
            tree.item_toks(items.first()?).0,
            tree.item_toks(items.last()?).1,
        );
        factors.push(Factor {
            head: head(&tree, items)
                .map_or("", |name| tokens.text(file, name))
                .to_string(),
            bytes: in_term(file, span(first).start)..in_term(file, span(last).end),
        });
    }
    Some(Product {
        variable: tokens.text(file, *variable).to_string(),
        factors,
    })
}

fn head<'c>(tree: &'c Cst, mut items: &'c [Item]) -> Option<TokIx> {
    while let [Item::Paren { inner, .. }] = items
        && let Expr::Seq(inner) = tree.expr(*inner)
        && !inner.iter().any(|item| matches!(item, Item::Times(_)))
    {
        items = inner;
    }

    match items {
        [Item::Name(name), ..] => Some(*name),
        _ => None,
    }
}
