// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! A term's outer forms, from antt's parser alone. Layout, comments, parentheses, level arguments and
//! the names of binders leave no trace.

use antt_elab::cst::Binder;
use antt_elab::cst::Case;
use antt_elab::cst::Cst;
use antt_elab::cst::Decl;
use antt_elab::cst::Expr;
use antt_elab::cst::ExprId;
use antt_elab::cst::Item;
use antt_elab::cst::LamBinder;
use antt_elab::layout::layout;
use antt_elab::parse::parse;
use antt_elab::token::TokIx;
use antt_elab::token::TokKind;
use antt_elab::token::Tokens;
use antt_elab::token::lex;
use antt_terms::StackBudget;

use crate::product::as_file;
use crate::stacks::on_large_stack;

/// Its parts are numbered. The whole is 0, and a part's children are in a row after it.
#[derive(Debug, Default, PartialEq)]
pub struct Parsed(Vec<Node>);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Kind {
    #[default]
    Other,
    /// A name that the term doesn't bind, with any arguments as its children.
    Applied,
    /// A name that it does.
    Variable,
    /// These two have one binder each, and their child is under it.
    Lambda,
    Pi,
    Product,
    /// What is matched, and then each case's pattern and body.
    Cases,
}

#[derive(Debug, Default, PartialEq)]
struct Node {
    kind: Kind,
    name: String,
    first: usize,
    count: usize,
}

impl Parsed {
    /// It reads the text as a snippet at column 0, and has no parts if that doesn't parse.
    pub fn new(text: &str) -> Parsed {
        let file = as_file(text);
        on_large_stack(move |stack| read(&file, stack).unwrap_or_default())
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// Its position in `Kind`.
    pub fn kind(&self, part: usize) -> u32 {
        self.0[part].kind as u32
    }

    pub fn name(&self, part: usize) -> &str {
        &self.0[part].name
    }

    /// Its first child. For a variable, how many binders are outside its own.
    pub fn first(&self, part: usize) -> u32 {
        self.0[part].first as u32
    }

    pub fn child_count(&self, part: usize) -> u32 {
        self.0[part].count as u32
    }
}

fn read(file: &str, stack: StackBudget) -> Option<Parsed> {
    let tokens = layout(file, lex(file).ok()?).ok()?;
    let tree = parse(file, &tokens, stack).ok()?;
    let [only] = tree.file[..] else {
        return None;
    };
    let Decl::Def { body, wh: None, .. } = tree.decl(only) else {
        return None;
    };

    let mut reader = Reader {
        file,
        tokens: &tokens,
        tree: &tree,
        nodes: vec![Node::default()],
        scope: Vec::new(),
        pending: vec![(0, 0, Unread::Expr(*body))],
    };
    while let Some((part, depth, unread)) = reader.pending.pop() {
        reader.scope.truncate(depth);
        match unread {
            Unread::Expr(expr) => reader.read_expr(part, expr),
            Unread::Items(items) => reader.read_items(part, items),
            Unread::Body(case) => reader.read_body(part, case),
        };
    }
    Some(Parsed(reader.nodes))
}

enum Unread<'a> {
    Expr(ExprId),
    Items(&'a [Item]),
    Body(&'a Case),
}

struct Reader<'a> {
    file: &'a str,
    tokens: &'a Tokens,
    tree: &'a Cst,
    nodes: Vec<Node>,
    scope: Vec<&'a str>,
    /// Each has its part, and the length of its scope.
    pending: Vec<(usize, usize, Unread<'a>)>,
}

/// A method that gives `None` leaves its part as `Other`.
impl<'a> Reader<'a> {
    fn read_expr(&mut self, mut part: usize, expr: ExprId) -> Option<()> {
        let mut names = Vec::new();
        let (kind, body) = match self.tree.expr(expr) {
            Expr::Seq(items) => return self.read_items(part, items),
            Expr::Lam { binders, body, .. } => {
                for binder in binders {
                    match binder {
                        LamBinder::Name(name) | LamBinder::Underscore(name) => names.push(name),
                        LamBinder::Typed(typed) => names.extend(&typed.names),
                        _ => return None,
                    }
                }
                (Kind::Lambda, body)
            }
            Expr::Pi { binders, cod, .. } => {
                for binder in binders {
                    match binder {
                        Binder::Typed(typed) => names.extend(&typed.names),
                        _ => return None,
                    }
                }
                (Kind::Pi, cod)
            }
            // No name is spelled like the arrow, so that binds none.
            Expr::Arrow { arrow, cod, .. } => {
                names.push(arrow);
                (Kind::Pi, cod)
            }
            _ => return None,
        };

        for name in names {
            self.scope.push(self.spelling(*name));
            self.nodes[part].kind = kind;
            part = self.add_child(part);
        }
        self.defer(part, Unread::Expr(*body));
        Some(())
    }

    fn read_items(&mut self, part: usize, items: &'a [Item]) -> Option<()> {
        if let [Item::Paren { inner, .. } | Item::Tail(inner)] = items {
            self.defer(part, Unread::Expr(*inner));
            return Some(());
        }
        if let [Item::Elim { scrut, cases, .. }] = items {
            let matched = Unread::Expr((*scrut)?);
            let cases = cases.cases.iter();
            let cases = cases.flat_map(|it| [Unread::Expr(it.lhs), Unread::Body(it)]);
            self.fill(part, Kind::Cases, [matched].into_iter().chain(cases));
            return Some(());
        }
        if items.iter().any(|item| self.may_be_operator(item)) {
            return None;
        }
        if let Some(times) = items.iter().position(|it| matches!(it, Item::Times(_))) {
            let sides = [&items[..times], &items[times + 1..]];
            self.fill(part, Kind::Product, sides.map(Unread::Items));
            return Some(());
        }

        let (name, arguments) = self.application(items)?;
        let root = name.split('.').next()?;
        match self.scope.iter().rposition(|it| *it == root) {
            None => {
                self.fill(
                    part,
                    Kind::Applied,
                    arguments.into_iter().map(Unread::Items),
                );
                self.nodes[part].name = name;
            }
            Some(depth) if name == root && arguments.is_empty() => {
                self.fill(part, Kind::Variable, []);
                self.nodes[part].first = depth;
            }
            Some(_) => return None,
        }
        Some(())
    }

    /// Only the scope says which names are constructors. Grouping a pattern must leave the
    /// positions of its binders and those in its body unchanged.
    fn read_body(&mut self, part: usize, case: &Case) -> Option<()> {
        let (first, last) = self.tree.expr_toks(case.lhs);
        for token in (first.0..=last.0).map(TokIx) {
            if !matches!(self.tokens.kind(token), TokKind::LParen | TokKind::RParen) {
                self.scope.push(self.spelling(token));
            }
        }
        self.read_expr(part, case.body)
    }

    /// Only the scope says which names are operators, so any symbol but these constants may be one.
    fn may_be_operator(&self, item: &Item) -> bool {
        let (Item::Name(name) | Item::QName(name)) = item else {
            return matches!(item, Item::SigmaBinder { .. } | Item::Sys(_));
        };
        let last = self.spelling(*name).rsplit('.').next().unwrap_or("");
        !last.starts_with(|it: char| it.is_alphanumeric() || matches!(it, '_' | '$'))
            && !["⊤", "⊥", "[]"].contains(&last)
    }

    /// The name at the head, with its fields, and each argument. It reads `((m).f a) b` as `m.f a b`.
    fn application(&self, mut items: &'a [Item]) -> Option<(String, Vec<&'a [Item]>)> {
        let (mut fields, mut arguments) = (String::new(), Vec::new());
        loop {
            let mut atoms = items.chunk_by(|_, next| matches!(next, Item::Proj(_)));
            let (head, projections) = atoms.next()?.split_first()?;
            for atom in atoms.rev() {
                match atom {
                    [Item::Levels { .. }] => {}
                    [Item::Times(_) | Item::NamedArg { .. }, ..] => return None,
                    [first, ..] if fields.is_empty() && !self.may_be_operator(first) => {
                        arguments.push(atom)
                    }
                    _ => return None,
                }
            }
            for projection in projections.iter().rev() {
                let field = self.spelling(self.tree.item_toks(projection).0);
                fields = format!(".{}{fields}", field.trim_start_matches('.'));
            }

            match head {
                Item::Name(name) | Item::QName(name) if !self.may_be_operator(head) => {
                    arguments.reverse();
                    return Some((format!("{}{fields}", self.spelling(*name)), arguments));
                }
                Item::Paren { inner, .. } => match self.tree.expr(*inner) {
                    Expr::Seq(inner) => items = inner,
                    _ => return None,
                },
                _ => return None,
            }
        }
    }

    fn fill(&mut self, part: usize, kind: Kind, children: impl IntoIterator<Item = Unread<'a>>) {
        self.nodes[part].kind = kind;
        for unread in children {
            let child = self.add_child(part);
            self.defer(child, unread);
        }
    }

    fn add_child(&mut self, part: usize) -> usize {
        let child = self.nodes.len();
        self.nodes.push(Node::default());
        let parent = &mut self.nodes[part];
        parent.first = child - parent.count;
        parent.count += 1;
        child
    }

    fn defer(&mut self, part: usize, unread: Unread<'a>) {
        self.pending.push((part, self.scope.len(), unread));
    }

    fn spelling(&self, token: TokIx) -> &'a str {
        self.tokens.text(self.file, token)
    }
}
