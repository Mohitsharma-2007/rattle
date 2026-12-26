// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What a file declares and names, from antt's parser alone.

use std::collections::BTreeSet;

use antt_elab::cst::Cst;
use antt_elab::cst::Decl;
use antt_elab::cst::DeclId;
use antt_elab::cst::Expr;
use antt_elab::cst::ExprId;
use antt_elab::cst::Item;
use antt_elab::cst::Mark;
use antt_elab::cst::RecField;
use antt_elab::layout::layout;
use antt_elab::parse::parse;
use antt_elab::token::ESCAPE_CLOSE;
use antt_elab::token::ESCAPE_OPEN;
use antt_elab::token::TokIx;
use antt_elab::token::TokKind;
use antt_elab::token::Tokens;
use antt_elab::token::lex;

pub struct Names(pub(crate) Vec<String>);

impl Names {
    pub fn count(&self) -> usize {
        self.0.len()
    }

    pub fn get(&self, index: usize) -> &str {
        &self.0[index]
    }
}

/// The functions that a file declares `pub`, including those in `mod _` and `mutual` blocks. A file
/// that doesn't parse has none, and checking it says why.
pub fn public_functions(text: &str) -> Names {
    read(text, |text, tokens, file| {
        let name = |(id, is_public)| match file.decl(id) {
            Decl::Sig { name, .. } if is_public => Some(tokens.text(text, *name).to_string()),
            _ => None,
        };
        outermost_in(file).into_iter().filter_map(name).collect()
    })
}

/// The children that a file declares by `pub mod`.
pub fn public_modules(text: &str) -> Names {
    read(text, |text, tokens, file| {
        let public = file.mods().into_iter().filter(|(_, is_public)| *is_public);
        Vec::from_iter(public.map(|(name, _)| tokens.text(text, name).to_string()))
    })
}

/// Each field of each function whose result is written as a record, as `function.field`.
pub fn given_fields(text: &str) -> Names {
    read(text, |text, tokens, file| {
        let mut found = Vec::new();
        for (id, _) in outermost_in(file) {
            let Decl::Def { body, .. } = file.decl(id) else {
                continue;
            };

            let function = tokens.text(text, file.first_of_a_decl(id));
            for field in fields_of(file, *body) {
                found.push(format!("{function}.{}", tokens.text(text, field.name)));
            }
        }
        found
    })
}

/// The paths by which a file may name other modules, with no `package.` and no escapes. Each may go on
/// past its module, to an item or a field.
pub fn named_paths(text: &str) -> Names {
    read(text, |text, tokens, file| {
        let plain = |path: &String| unescaped(path.strip_prefix("package.").unwrap_or(path));
        paths_in(text, tokens, file).iter().map(plain).collect()
    })
}

pub(crate) fn unescaped(name: &str) -> String {
    name.replace([ESCAPE_OPEN, ESCAPE_CLOSE], "")
}

fn read(text: &str, find: fn(&str, &Tokens, &Cst) -> Vec<String>) -> Names {
    let text = text.to_string();
    let found = crate::stacks::on_large_stack(move |stack| {
        let tokens = layout(&text, lex(&text).ok()?).ok()?;
        let file = parse(&text, &tokens, stack).ok()?;
        Some(find(&text, &tokens, &file))
    });
    Names(found.unwrap_or_default())
}

fn paths_in(text: &str, tokens: &Tokens, file: &Cst) -> BTreeSet<String> {
    let (mut paths, mut in_uses) = (BTreeSet::new(), BTreeSet::new());
    for leaf in file.uses().into_iter().chain(file.uses_in_the_body()) {
        // A name in braces is an item's, though a module may be spelled the same.
        let whole = leaf.whole(text, tokens);
        let around = whole.rsplit_once('.').filter(|_| !leaf.groups.is_empty());
        paths.insert(around.map_or(&*whole, |(module, _)| module).to_string());
        in_uses.extend(leaf.groups.into_iter().chain([leaf.path]));
    }

    let others = (0..).map(TokIx).take(tokens.len());
    let dotted = others.filter(|it| tokens.kind(*it) == TokKind::QName && !in_uses.contains(it));
    paths.extend(dotted.map(|it| tokens.text(text, it).to_string()));
    paths
}

fn fields_of(file: &Cst, mut result: ExprId) -> &[RecField] {
    loop {
        result = match file.expr(result) {
            Expr::Lam { body, .. } | Expr::Let { body, .. } | Expr::Unfold { body, .. } => *body,
            Expr::Seq(items) => match items.as_slice() {
                [Item::RecordLit { fields, .. }] => return fields,
                [Item::Paren { inner, .. }] => *inner,
                _ => return &[],
            },
            _ => return &[],
        };
    }
}

/// The declarations that are in no function, each with whether it is marked `pub`.
fn outermost_in(file: &Cst) -> Vec<(DeclId, bool)> {
    let mut found = Vec::new();
    let mut pending = Vec::from_iter(file.file.iter().rev().map(|&id| (id, false)));

    while let Some((id, is_public)) = pending.pop() {
        match &file.decls[id.0 as usize] {
            Decl::Marked { mark, inner, .. } => {
                pending.push((*inner, is_public || matches!(mark, Mark::Pub)))
            }
            // A block's `pub` is its own: what is in it stays private unless it is marked there.
            Decl::Mutual(body) | Decl::Module { body, .. } => {
                pending.extend(body.items.iter().rev().map(|&id| (id, false)))
            }
            _ => found.push((id, is_public)),
        }
    }
    found
}
