// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! SQL text to a `Statement`. Pure.
//!
//! The statements: CREATE TABLE, DROP TABLE, INSERT, SELECT (WHERE, GROUP
//! BY, HAVING, ORDER BY, LIMIT and OFFSET, `count(*)`, `count(expr)` and
//! the aggregates `sum`, `avg`, `min` and `max` in the SELECT list, HAVING
//! and ORDER BY), UPDATE, DELETE, BEGIN, COMMIT and ROLLBACK, one per call,
//! an ending `;` allowed. Keywords and names are case-insensitive; a name is
//! kept in lowercase. Values from the program go in as `?` parameters, never
//! into the text.
//!
//! A SELECT may name its tables with aliases and `[INNER] JOIN ... ON` more
//! of them; a column may then be written `t.col`.
//!
//! `group`, `having`, `inner`, `join` and `on` are reserved words and cannot
//! be names. The
//! aggregate names `sum`, `avg`, `min` and `max` are not reserved: they are
//! read as functions only when `(` follows, and stay usable as column or
//! table names otherwise, as `count` already is.

use crate::value::{Type, Value};

/// The most tokens one statement may have.
pub const MAX_TOKENS: usize = 100_000;

/// How deep an expression may nest.
pub const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    /// The digits of an integer literal, without a sign; the parser reads
    /// them with the sign in front so that `i64::MIN` can be written.
    Int(String),
    Text(String),
    Param,
    Symbol(&'static str),
}

const SYMBOLS: [&str; 17] = ["<=", ">=", "!=", "<>", "||", "(", ")", ",", ";", "*", "=", "<", ">", "+", "-", "/", "."];

fn lex(sql: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = sql.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if out.len() >= MAX_TOKENS {
            return Err(format!("more than {MAX_TOKENS} tokens"));
        }
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '-' && chars.get(i + 1) == Some(&'-') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Token::Word(chars[start..i].iter().collect::<String>().to_ascii_lowercase()));
        } else if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            out.push(Token::Int(text));
        } else if c == '\'' {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("a string is not closed".into()),
                    Some('\'') if chars.get(i + 1) == Some(&'\'') => {
                        text.push('\'');
                        i += 2;
                    }
                    Some('\'') => {
                        i += 1;
                        break;
                    }
                    Some(&other) => {
                        text.push(other);
                        i += 1;
                    }
                }
            }
            out.push(Token::Text(text));
        } else if c == '?' {
            out.push(Token::Param);
            i += 1;
        } else {
            let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let symbol = SYMBOLS.iter().find(|s| rest.starts_with(*s)).ok_or_else(|| format!("unexpected {c:?}"))?;
            out.push(Token::Symbol(symbol));
            i += symbol.chars().count();
        }
    }
    Ok(out)
}

/// A binary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Concat,
}

/// An aggregate function over the rows of a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agg {
    Sum,
    Avg,
    Min,
    Max,
}

/// An expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Value(Value),
    /// The `?` with this index, from 0.
    Param(usize),
    Column(String),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    /// `IS NULL`, or `IS NOT NULL` when the flag is set.
    IsNull(Box<Expr>, bool),
    Binary(Op, Box<Expr>, Box<Expr>),
    /// `sum`, `avg`, `min` or `max` over one expression, per group.
    Agg(Agg, Box<Expr>),
    /// `count(*)` when `None`, or `count(expr)` counting the rows where
    /// `expr` is not NULL, when `Some`.
    Count(Option<Box<Expr>>),
}

/// A column in CREATE TABLE.
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnDef {
    pub name: String,
    pub ty: Type,
    pub primary_key: bool,
    pub not_null: bool,
}

/// One thing a SELECT returns.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    All,
    Expr(Expr, String),
}

/// `[INNER] JOIN table [[AS] alias] ON condition`.
#[derive(Clone, Debug, PartialEq)]
pub struct Join {
    pub table: String,
    pub alias: Option<String>,
    pub on: Expr,
}

/// One statement.
#[derive(Clone, Debug, PartialEq)]
pub enum Statement {
    CreateTable { name: String, columns: Vec<ColumnDef>, if_not_exists: bool },
    DropTable { name: String, if_exists: bool },
    Insert { table: String, columns: Option<Vec<String>>, rows: Vec<Vec<Expr>> },
    Select { table: String, alias: Option<String>, joins: Vec<Join>, picks: Vec<Pick>, filter: Option<Expr>, group: Vec<Expr>, having: Option<Expr>, order: Vec<(Expr, bool)>, limit: Option<Expr>, offset: Option<Expr> },
    Update { table: String, set: Vec<(String, Expr)>, filter: Option<Expr> },
    Delete { table: String, filter: Option<Expr> },
    Begin,
    Commit,
    Rollback,
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    params: usize,
    depth: usize,
    /// Whether the expression being parsed may call an aggregate.
    agg: bool,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Token::Word(w)) if w == word)
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = self.is_word(word);
        if found {
            self.at += 1;
        }
        found
    }

    fn word(&mut self, word: &str) -> Result<(), String> {
        if self.eat_word(word) { Ok(()) } else { Err(format!("expected {}", word.to_ascii_uppercase())) }
    }

    fn eat(&mut self, symbol: &str) -> bool {
        let found = matches!(self.peek(), Some(Token::Symbol(s)) if *s == symbol);
        if found {
            self.at += 1;
        }
        found
    }

    fn symbol(&mut self, symbol: &str) -> Result<(), String> {
        if self.eat(symbol) { Ok(()) } else { Err(format!("expected {symbol}")) }
    }

    fn name(&mut self) -> Result<String, String> {
        match self.next() {
            Some(Token::Word(w)) if !KEYWORDS.contains(&w.as_str()) => Ok(w),
            _ => Err("expected a name".into()),
        }
    }

    /// The alias after a table of FROM: `AS a`, or a bare word that does not
    /// begin what follows. `LEFT` and its like are refused as bare aliases, so
    /// that `a LEFT JOIN b` is never read as an inner join of `a` as `left`.
    fn alias(&mut self) -> Result<Option<String>, String> {
        if self.eat_word("as") {
            return self.name().map(Some);
        }
        match self.peek() {
            Some(Token::Word(w)) if NOT_INNER.contains(&w.as_str()) => Err(format!("{} JOIN is not supported", w.to_ascii_uppercase())),
            Some(Token::Word(w)) if w != "where" && !KEYWORDS.contains(&w.as_str()) => self.name().map(Some),
            _ => Ok(None),
        }
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Result<T, String>) -> Result<Vec<T>, String> {
        let mut out = vec![item(self)?];
        while self.eat(",") {
            out.push(item(self)?);
        }
        Ok(out)
    }

    fn expr(&mut self) -> Result<Expr, String> {
        // At the top level of a clause the depth is 0; nested calls (a
        // parenthesized subexpression, an aggregate argument) are checked
        // by the enclosing top-level call instead.
        let top_level = self.depth == 0;
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(format!("an expression nests deeper than {MAX_DEPTH}"));
        }
        let out = self.or();
        self.depth -= 1;
        let expr = out?;
        // The `self.depth = start` resets in the operator-chain functions
        // forget the depth of an already-built left subtree, so the tree
        // itself is measured here: a chain of operators around a deeply
        // nested subtree is deeper than either part alone.
        if top_level && expr_depth(&expr) > MAX_DEPTH {
            return Err(format!("an expression nests deeper than {MAX_DEPTH}"));
        }
        Ok(expr)
    }

    /// An expression where an aggregate call is allowed: the SELECT list,
    /// HAVING and ORDER BY. Everywhere else a call is an error.
    fn agg_expr(&mut self) -> Result<Expr, String> {
        self.agg = true;
        let out = self.expr();
        self.agg = false;
        out
    }

    fn or(&mut self) -> Result<Expr, String> {
        let start = self.depth;
        let mut left = self.and()?;
        // Every operator nests the expression one deeper, so the depth limit
        // counts a chain of operators as well as parentheses.
        while self.eat_word("or") {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err(format!("an expression nests deeper than {MAX_DEPTH}"));
            }
            let right = self.and()?;
            left = Expr::Binary(Op::Or, Box::new(left), Box::new(right));
        }
        self.depth = start;
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, String> {
        let start = self.depth;
        let mut left = self.not()?;
        // Every operator nests the expression one deeper, so the depth limit
        // counts a chain of operators as well as parentheses.
        while self.eat_word("and") {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err(format!("an expression nests deeper than {MAX_DEPTH}"));
            }
            let right = self.not()?;
            left = Expr::Binary(Op::And, Box::new(left), Box::new(right));
        }
        self.depth = start;
        Ok(left)
    }

    fn not(&mut self) -> Result<Expr, String> {
        if self.eat_word("not") {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err(format!("an expression nests deeper than {MAX_DEPTH}"));
            }
            let inner = self.not();
            self.depth -= 1;
            return Ok(Expr::Not(Box::new(inner?)));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> Result<Expr, String> {
        let left = self.additive()?;
        if self.eat_word("is") {
            let negated = self.eat_word("not");
            self.word("null")?;
            return Ok(Expr::IsNull(Box::new(left), negated));
        }
        let op = match self.peek() {
            Some(Token::Symbol("=")) => Op::Eq,
            Some(Token::Symbol("!=" | "<>")) => Op::Ne,
            Some(Token::Symbol("<")) => Op::Lt,
            Some(Token::Symbol("<=")) => Op::Le,
            Some(Token::Symbol(">")) => Op::Gt,
            Some(Token::Symbol(">=")) => Op::Ge,
            _ => return Ok(left),
        };
        self.at += 1;
        Ok(Expr::Binary(op, Box::new(left), Box::new(self.additive()?)))
    }

    fn additive(&mut self) -> Result<Expr, String> {
        let start = self.depth;
        let mut left = self.multiplicative()?;
        // Every operator nests the expression one deeper, so the depth limit
        // counts a chain of operators as well as parentheses.
        loop {
            let op = match self.peek() {
                Some(Token::Symbol("+")) => Op::Add,
                Some(Token::Symbol("-")) => Op::Sub,
                Some(Token::Symbol("||")) => Op::Concat,
                _ => break,
            };
            self.at += 1;
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err(format!("an expression nests deeper than {MAX_DEPTH}"));
            }
            let right = self.multiplicative()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        self.depth = start;
        Ok(left)
    }

    fn multiplicative(&mut self) -> Result<Expr, String> {
        let start = self.depth;
        let mut left = self.unary()?;
        // Every operator nests the expression one deeper, so the depth limit
        // counts a chain of operators as well as parentheses.
        loop {
            let op = match self.peek() {
                Some(Token::Symbol("*")) => Op::Mul,
                Some(Token::Symbol("/")) => Op::Div,
                _ => break,
            };
            self.at += 1;
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err(format!("an expression nests deeper than {MAX_DEPTH}"));
            }
            let right = self.unary()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        self.depth = start;
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("-") {
            // A sign directly before digits is part of the literal, so the
            // smallest integer can be written even though its digits alone
            // are one past `i64::MAX`.
            if let Some(Token::Int(text)) = self.peek().cloned() {
                self.at += 1;
                return int_expr(&text, true);
            }
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err(format!("an expression nests deeper than {MAX_DEPTH}"));
            }
            let inner = self.unary();
            self.depth -= 1;
            return Ok(Expr::Neg(Box::new(inner?)));
        }
        match self.next() {
            Some(Token::Int(text)) => int_expr(&text, false),
            Some(Token::Text(t)) => Ok(Expr::Value(Value::Text(t))),
            Some(Token::Param) => {
                self.params += 1;
                Ok(Expr::Param(self.params - 1))
            }
            Some(Token::Word(w)) if w == "null" => Ok(Expr::Value(Value::Null)),
            Some(Token::Word(w))
                if matches!(w.as_str(), "sum" | "avg" | "min" | "max" | "count")
                    && matches!(self.peek(), Some(Token::Symbol("("))) =>
            {
                if !self.agg {
                    return Err("an aggregate is not allowed here".into());
                }
                let name = w.clone();
                self.symbol("(")?;
                if name == "count" && self.eat("*") {
                    self.symbol(")")?;
                    return Ok(Expr::Count(None));
                }
                let inner = self.expr()?;
                self.symbol(")")?;
                if name == "count" {
                    Ok(Expr::Count(Some(Box::new(inner))))
                } else {
                    let agg = match name.as_str() {
                        "sum" => Agg::Sum,
                        "avg" => Agg::Avg,
                        "min" => Agg::Min,
                        _ => Agg::Max,
                    };
                    Ok(Expr::Agg(agg, Box::new(inner)))
                }
            }
            Some(Token::Word(w)) if !KEYWORDS.contains(&w.as_str()) => {
                // `t.col`: a name never holds a `.`, so the two parts stay one.
                if self.eat(".") {
                    let column = self.name()?;
                    Ok(Expr::Column(format!("{w}.{column}")))
                } else {
                    Ok(Expr::Column(w))
                }
            }
            Some(Token::Symbol("(")) => {
                let inner = self.expr()?;
                self.symbol(")")?;
                Ok(inner)
            }
            _ => Err("expected a value".into()),
        }
    }

    fn statement(&mut self) -> Result<Statement, String> {
        let Some(Token::Word(first)) = self.next() else { return Err("expected a statement".into()) };
        match first.as_str() {
            "create" => {
                self.word("table")?;
                let if_not_exists = self.eat_word("if");
                if if_not_exists {
                    self.word("not")?;
                    self.word("exists")?;
                }
                let name = self.name()?;
                self.symbol("(")?;
                let columns = self.list(|p| {
                    let name = p.name()?;
                    let ty = if p.eat_word("integer") || p.eat_word("int") {
                        Type::Integer
                    } else if p.eat_word("text") {
                        Type::Text
                    } else {
                        return Err(format!("column {name}: the type must be INTEGER or TEXT"));
                    };
                    let (mut primary_key, mut not_null) = (false, false);
                    loop {
                        if p.eat_word("primary") {
                            p.word("key")?;
                            primary_key = true;
                        } else if p.eat_word("not") {
                            p.word("null")?;
                            not_null = true;
                        } else {
                            break;
                        }
                    }
                    Ok(ColumnDef { name, ty, primary_key, not_null: not_null || primary_key })
                })?;
                self.symbol(")")?;
                Ok(Statement::CreateTable { name, columns, if_not_exists })
            }
            "drop" => {
                self.word("table")?;
                let if_exists = self.eat_word("if");
                if if_exists {
                    self.word("exists")?;
                }
                Ok(Statement::DropTable { name: self.name()?, if_exists })
            }
            "insert" => {
                self.word("into")?;
                let table = self.name()?;
                let columns = if self.eat("(") {
                    let names = self.list(Parser::name)?;
                    self.symbol(")")?;
                    Some(names)
                } else {
                    None
                };
                self.word("values")?;
                let rows = self.list(|p| {
                    p.symbol("(")?;
                    let row = p.list(Parser::expr)?;
                    p.symbol(")")?;
                    Ok(row)
                })?;
                Ok(Statement::Insert { table, columns, rows })
            }
            "select" => {
                let mut index = 0;
                let picks = self.list(|p| {
                    index += 1;
                    if p.eat("*") {
                        return Ok(Pick::All);
                    }
                    let expr = p.agg_expr()?;
                    let label = if p.eat_word("as") {
                        p.name()?
                    } else if let Expr::Column(name) = &expr {
                        name.rsplit('.').next().unwrap_or(name).to_string()
                    } else if expr == Expr::Count(None) {
                        "count".into()
                    } else {
                        format!("column{index}")
                    };
                    Ok(Pick::Expr(expr, label))
                })?;
                self.word("from")?;
                let table = self.name()?;
                let alias = self.alias()?;
                let mut joins = Vec::new();
                loop {
                    if self.eat_word("inner") {
                        self.word("join")?;
                    } else if !self.eat_word("join") {
                        break;
                    }
                    let table = self.name()?;
                    let alias = self.alias()?;
                    self.word("on")?;
                    joins.push(Join { table, alias, on: self.expr()? });
                }
                let filter = if self.eat_word("where") { Some(self.expr()?) } else { None };
                let mut group = Vec::new();
                if self.eat_word("group") {
                    self.word("by")?;
                    group = self.list(Parser::expr)?;
                }
                let having = if self.eat_word("having") { Some(self.agg_expr()?) } else { None };
                let mut order = Vec::new();
                if self.eat_word("order") {
                    self.word("by")?;
                    order = self.list(|p| {
                        let expr = p.agg_expr()?;
                        let descending = if p.eat_word("desc") {
                            true
                        } else {
                            p.eat_word("asc");
                            false
                        };
                        Ok((expr, descending))
                    })?;
                }
                let (mut limit, mut offset) = (None, None);
                if self.eat_word("limit") {
                    limit = Some(self.expr()?);
                    if self.eat_word("offset") {
                        offset = Some(self.expr()?);
                    }
                }
                Ok(Statement::Select { table, alias, joins, picks, filter, group, having, order, limit, offset })
            }
            "update" => {
                let table = self.name()?;
                self.word("set")?;
                let set = self.list(|p| {
                    let column = p.name()?;
                    p.symbol("=")?;
                    Ok((column, p.expr()?))
                })?;
                let filter = if self.eat_word("where") { Some(self.expr()?) } else { None };
                Ok(Statement::Update { table, set, filter })
            }
            "delete" => {
                self.word("from")?;
                let table = self.name()?;
                let filter = if self.eat_word("where") { Some(self.expr()?) } else { None };
                Ok(Statement::Delete { table, filter })
            }
            "begin" => Ok(Statement::Begin),
            "commit" => Ok(Statement::Commit),
            "rollback" => Ok(Statement::Rollback),
            other => Err(format!("unknown statement {}", other.to_ascii_uppercase())),
        }
    }
}

/// One integer literal, with `negative` set when a `-` preceded its digits.
fn int_expr(text: &str, negative: bool) -> Result<Expr, String> {
    let literal = if negative { format!("-{text}") } else { text.to_string() };
    let n: i64 = literal.parse().map_err(|_| format!("{literal} is too large for an integer"))?;
    Ok(Expr::Value(Value::Int(n)))
}

/// The depth of an expression tree: a leaf is 1 deep, and each constructor
/// adds one. Iterative, so a deep tree cannot overflow the call stack; the
/// parser's `MAX_DEPTH` bounds the result, so evaluation and dropping of an
/// accepted expression never recurse deeper than that bound.
fn expr_depth(expr: &Expr) -> usize {
    let mut max_depth = 0;
    let mut stack = vec![(expr, 1)];
    while let Some((e, d)) = stack.pop() {
        max_depth = max_depth.max(d);
        match e {
            Expr::Value(_) | Expr::Param(_) | Expr::Column(_) | Expr::Count(None) => {}
            Expr::Not(inner) | Expr::Neg(inner) | Expr::IsNull(inner, _) => stack.push((inner, d + 1)),
            Expr::Binary(_, a, b) => {
                stack.push((a, d + 1));
                stack.push((b, d + 1));
            }
            Expr::Agg(_, inner) => stack.push((inner, d + 1)),
            Expr::Count(Some(inner)) => stack.push((inner, d + 1)),
        }
    }
    max_depth
}

/// Words that can't be names. `group` and `having` are reserved; the
/// aggregate names `sum`, `avg`, `min` and `max` are not — they are read as
/// functions only when `(` follows.
const NOT_INNER: [&str; 6] = ["cross", "full", "left", "natural", "outer", "right"];

const KEYWORDS: [&str; 35] = [
    "and", "as", "asc", "begin", "by", "commit", "create", "delete", "desc", "drop", "exists", "from", "group", "having",
    "if", "inner", "insert", "into", "is", "join", "key", "limit", "not", "null", "offset", "on", "or", "order", "primary", "rollback",
    "select", "set", "table", "update", "values",
];

/// One statement and how many `?` it has.
pub fn parse(sql: &str) -> Result<(Statement, usize), String> {
    let mut parser = Parser { tokens: lex(sql)?, at: 0, params: 0, depth: 0, agg: false };
    let statement = parser.statement()?;
    parser.eat(";");
    if parser.at < parser.tokens.len() {
        return Err("more after the end of the statement".into());
    }
    Ok((statement, parser.params))
}
