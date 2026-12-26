// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

use crate::digest::Hashed as _;
use crate::{FrontErrorKind, Session, door};
use antt_terms::{ErrorKind, StackBudget};

#[path = "../tests/common/judged.rs"]
mod judged;
pub(crate) use judged::judged;

fn opened(fresh: antt_terms::Globals) -> Session {
    Session::with_globals(judged(fresh))
}

fn session(stack: StackBudget) -> Session {
    opened(antt_terms::Globals::on(stack))
}

fn load(src: &str) -> Result<Session, crate::FrontError> {
    let mut s = session(antt_terms::StackBudget::UNLIMITED);
    s.load(src)?;
    Ok(s)
}

/// The body of a definition, printed as it stands.
fn body(s: &Session, name: &str) -> String {
    (s.normal_form(name, as_it_stands)).unwrap_or_else(|e| panic!("{}", e.message))
}

fn as_it_stands(
    g: &antt_terms::Globals,
    d: antt_terms::syntax::DefId,
) -> Result<antt_terms::syntax::TmId, crate::refusal::Refusal> {
    Ok(g.def(d).and_then(|it| it.body.term()).expect("a body"))
}

fn kind(src: &str) -> (FrontErrorKind, Option<(usize, usize)>) {
    match load(src) {
        Ok(_) => panic!("accepted, but a rejection was expected:\n{src}"),
        Err(e) => (e.kind, e.pos),
    }
}

/// The rejection's kind and message.
fn rejection(src: &str) -> (FrontErrorKind, String) {
    match load(src) {
        Ok(_) => panic!("accepted, but a rejection was expected:\n{src}"),
        Err(e) => (e.kind, e.message),
    }
}

const CHURCH: &str = "\
-- Church numerals over glued definitions
Nat : Type 1
Nat = (N : Type 0) → (N → N) → N → N

five : Nat
five = λ N s z. s (s (s (s (s z))))

add : Nat → Nat → Nat
add = λ m n N s z. m N s (n N s z)

mul : Nat → Nat → Nat
mul = λ m n N s z. m N (n N s) z

ten : Nat
ten = add five five

hundred : Nat
hundred = mul ten ten

-- η over a glued definition: λ x. add x  is  add
addEta : Nat → Nat → Nat
addEta = λ x. add x
";

#[test]
fn church_file_loads() {
    let s = load(CHURCH).unwrap();
    assert_eq!(s.items().len(), 7);
    assert_eq!(
        s.type_of("add", StackBudget::UNLIMITED).unwrap(),
        "Nat → Nat → Nat"
    );
}

#[test]
fn level_parameters_and_instantiation() {
    let s = load(
        "id {α} : (A : Type α) → A → A
id = λ A x. x

const {α β} : (A : Type α) (B : Type β) → A → B → A
const = λ A B x y. x

idid : (A : Type 3) → A → A
idid = id {4} ((A : Type 3) → A → A) (id {3})

-- Type (1 ⊔ (α+1)) and Type (α+1) are the same universe
T {α} : Type ((1 ⊔ (α + 1)) + 1)
T = Type (α + 1)
",
    )
    .unwrap();
    assert_eq!(
        s.type_of("const", StackBudget::UNLIMITED).unwrap(),
        "(A : Type α) → (B : Type β) → A → B → A"
    );
    assert_eq!(
        s.type_of("T", StackBudget::UNLIMITED).unwrap(),
        "Type (α + 2)"
    );
}

#[test]
fn records_parse_check_and_project() {
    let s = load(
        "Pointed : Type 1
Pointed = {A : Type 0; a : A}

mk : (N : Type 0) → N → Pointed
mk = λ N n. record {A = N; a = n}

point : (p : Pointed) → p.A
point = λ p. p.a

-- a record type passed as an argument is not mistaken for level arguments
K : Type 1 → Type 1
K = λ X. X
KP : Type 1
KP = K {A : Type 0; a : A}
",
    )
    .unwrap();
    assert_eq!(body(&s, "KP"), "K {A : Type 0; a : A}");
    assert_eq!(
        s.type_of("point", StackBudget::UNLIMITED).unwrap(),
        "(p : Pointed) → p.A"
    );
}

#[test]
fn front_end_errors_have_kinds_and_positions() {
    // unbound name (a later definition), reported at the use
    let (k, pos) = kind("a : Type 1\na = b\nb : Type 1\nb = Type 0\n");
    assert_eq!(k, FrontErrorKind::UnboundName);
    assert_eq!(pos, Some((2, 5)));
    // a definition mentioning itself
    assert_eq!(
        kind("loop : Type 0\nloop = loop\n").0,
        FrontErrorKind::UnboundName
    );
    // unknown level parameter
    assert_eq!(
        kind("u : Type (β + 1)\nu = Type β\n").0,
        FrontErrorKind::UnboundName
    );
    // parse errors
    assert_eq!(kind("x : Type 0 Type\nx = x\n").0, FrontErrorKind::Parse);
    assert_eq!(kind("x : Type 1\ny = Type 0\n").0, FrontErrorKind::Parse); // signature/definition name mismatch
    assert_eq!(kind("x : Type 1\n").0, FrontErrorKind::Parse); // no defining equation
    assert_eq!(kind("x : Type 1\nx = λ. x\n").0, FrontErrorKind::Parse);
    // kernel errors pass through with their kind, positioned at the declaration
    let (k, pos) = kind("A : Type 1\nA = Type 0\n\nU : Type 0\nU = Type 0\n");
    assert_eq!(k, FrontErrorKind::Kernel(ErrorKind::TypeMismatch));
    assert_eq!(pos, Some((4, 1)));
    assert_eq!(
        kind("h : Type 1\nh = ?\n").0,
        FrontErrorKind::Kernel(ErrorKind::MetaInKernel)
    );
    assert_eq!(
        kind("l : Type 1\nl = let x : Type 0 = Type 0 in x\n").0,
        FrontErrorKind::Kernel(ErrorKind::TypeMismatch)
    );
}

#[test]
fn parser_error_spans_end_on_utf8_character_boundaries() {
    for (src, token) in [
        ("→ : Type 1\n", '→'),
        ("é : Type 1\n", 'é'),
        ("f : Type 1\nf = →\n", '→'),
    ] {
        let error = load(src)
            .err()
            .expect("a multibyte token must be refused here");
        assert_eq!(error.kind, FrontErrorKind::Parse, "{src:?}: {error}");
        let span = error.span.expect("a source span");
        let at = src.find(token).expect("the token");
        assert_eq!(span, (at, at + token.len_utf8()), "{src:?}: {error}");
        assert!(
            src.is_char_boundary(span.0) && src.is_char_boundary(span.1),
            "{src:?}: {span:?}"
        );
    }
}

/// EOF has no byte to cover: the half-open span is empty, and the IDE makes it visible.
#[test]
fn parser_eof_spans_are_bounded_and_empty() {
    for (src, multibyte_at_eof) in [
        ("x : Type 1\nx = ", false),
        ("x : Type 1\nx = \n", false),
        ("x : Type 1\nx = λ", true),
        ("x : Type 1\nx = λ\n", false),
    ] {
        let error = load(src)
            .err()
            .expect("an incomplete definition must be refused");
        assert_eq!(error.kind, FrontErrorKind::Parse, "{src:?}: {error}");
        let span = error.span.expect("a source span");
        assert_eq!(span, (src.len(), src.len()), "{src:?}: {error}");
        assert_eq!(
            error.pos,
            Some(crate::lexer::line_col(src, src.len())),
            "{src:?}: {error}"
        );
        assert!(
            src.is_char_boundary(span.0) && src.is_char_boundary(span.1),
            "{src:?}: {span:?}"
        );
        assert_eq!(
            src.chars().next_back().is_some_and(|c| c.len_utf8() > 1),
            multibyte_at_eof,
            "{src:?}"
        );
    }
}

#[test]
fn data_constructor_error_span_ends_at_the_logical_block_end() {
    let src = "data D : Type 0 where\n  c : Type 0\n  d :\n";
    let error = load(src)
        .err()
        .expect("the incomplete constructor must be refused");
    assert_eq!(error.kind, FrontErrorKind::Parse, "{error}");
    assert_eq!(error.span, Some((40, 40)), "{error}");
    assert_eq!(error.pos, Some(crate::lexer::line_col(src, 40)), "{error}");
}

#[test]
fn definition_error_span_does_not_cover_the_next_declaration() {
    let src = "x : Type 1\nx = \ny : Type 1\ny = Type 0\n";
    let error = load(src)
        .err()
        .expect("the incomplete definition must be refused");
    assert_eq!(error.kind, FrontErrorKind::Parse, "{error}");
    assert!(
        error
            .message
            .contains("expected a term, found the end of the declaration"),
        "{error}"
    );
    assert_eq!(error.span, Some((16, 16)), "{error}");
    assert_eq!(error.pos, Some(crate::lexer::line_col(src, 16)), "{error}");
}

#[test]
fn error_spans_normalize_invalid_offsets() {
    use crate::parser::{error_span, normalize_offset};

    let src = "aλé";
    for off in 0..=src.len() + 3 {
        let expected = (0..=off.min(src.len()))
            .rev()
            .find(|&at| src.is_char_boundary(at))
            .expect("zero is a boundary");
        assert_eq!(normalize_offset(src, off), expected, "offset {off}");

        let (start, end) = error_span(src, src.len(), off);
        assert_eq!(start, expected, "offset {off}");
        assert!(
            start <= end && end <= src.len(),
            "offset {off}: {start}..{end}"
        );
        assert!(
            src.is_char_boundary(start) && src.is_char_boundary(end),
            "offset {off}: {start}..{end}"
        );
        let expected_end = match src[start..].chars().next() {
            Some(c) => start + c.len_utf8(),
            None => start,
        };
        assert_eq!(end, expected_end, "offset {off}");
    }
    assert_eq!(normalize_offset(src, usize::MAX), src.len());
    assert_eq!(
        error_span(src, src.len(), usize::MAX),
        (src.len(), src.len())
    );
    assert_eq!(error_span("", 0, usize::MAX), (0, 0));

    // A logical end before the next character bounds both the start and the end.
    assert_eq!(error_span(src, 3, 2), (1, 3));
    assert_eq!(error_span(src, 3, 3), (3, 3));
    assert_eq!(error_span(src, 3, 4), (3, 3));
    assert_eq!(error_span(src, 3, usize::MAX), (3, 3));
}

/// A system has no trailing bar: after `|` a face must stand. (After the FIRST face's bar the reader
/// took `]`, by way of the list that may be empty, `[ ]`; after a later one it never did.)
#[test]
fn a_systems_trailing_bar_is_refused() {
    let sys = |s: &str| format!("t : (A : Type 0) → (a : A) → A\nt = λ A a. {s}\n");
    for (s, col) in [
        ("[⊤ ↦ a | ]", 21),
        ("[⊤ ↦ a |]", 20),
        ("[⊤ ↦ a | ⊤ ↦ a | ]", 29),
    ] {
        let e = load(&sys(s)).err().expect(s);
        assert_eq!(e.kind, crate::FrontErrorKind::Parse, "{s}: {e}");
        assert_eq!(e.pos, Some((2, col)), "{s}: {e}");
    }
    let e = load(&sys("[⊤ ↦ a | ]")).err().expect("refused");
    assert!(
        e.message
            .starts_with("a face `φ ↦ t` is expected after `|`"),
        "{e}"
    );
    // a path constructor's boundary is read the same way
    let hit = |b: &str| format!("data S : Type 0 where\n  base : S\n  loop : (i : 𝕀) → S {b}\n");
    let e = load(&hit("[i = 0 ↦ base | ]")).err().expect("refused");
    assert!(
        e.message
            .starts_with("a face `φ ↦ t` is expected after `|`"),
        "{e}"
    );
    load(&hit("[i = 0 ↦ base | i = 1 ↦ base]")).unwrap();
    load(&sys("[⊤ ↦ a]")).unwrap();
    load(&sys("[⊤ ↦ a | ⊤ ↦ a]")).unwrap();
}

/// An annotated λ binder names at least one variable: an empty group binds nothing, so a name dropped
/// from one would go unseen. Refused where the first name should stand, wherever the group stands
/// among the binders.
#[test]
fn an_empty_binder_group_is_refused() {
    for (body, col) in [
        ("λ A ( : 𝕀). A", 11),
        ("λ ( : 𝕀) A. A", 9),
        ("λ ( : 𝕀). Type 0", 9),
        ("λ A ( : 𝔽). A", 11),
        ("λ A (i : 𝕀) ( : 𝕀). A", 19),
        ("λ A (). A", 10),
    ] {
        let e = load(&format!("t : Type 0 → Type 0\nt = {body}\n"))
            .err()
            .expect(body);
        assert_eq!(e.kind, crate::FrontErrorKind::Parse, "{body}: {e}");
        assert_eq!(e.pos, Some((2, col)), "{body}: {e}");
        assert!(
            e.message
                .starts_with("an annotated λ binder names at least one"),
            "{body}: {e}"
        );
    }
    load("t : Type 0 → 𝕀 → 𝕀 → Type 0\nt = λ A (i j : 𝕀). A\n").unwrap();
}

#[test]
fn layout_comments_and_dots() {
    let s = load(
        "{- a block comment
spanning an unindented line
-}
-- a definition may span indented lines; comments may sit anywhere
pair : (A : Type 0)
       (B : Type 0)
     → Type 0              -- the codomain
pair = λ A B.
  {fst : A;   {- inline -}
   snd : B}

swap : (A B : Type 0) → pair A B → pair B A
swap = λ A B p. record {fst = p.snd; snd = p.fst}
",
    )
    .unwrap();
    assert_eq!(
        s.type_of("swap", StackBudget::UNLIMITED).unwrap(),
        "(A : Type 0) → (B : Type 0) → pair A B → pair B A"
    );
    // a dot ends a binder's names, with white space after it, or begins a projection, with none
    // around it; any other dot is an error at the dot
    let id = |body: &str| format!("N : Type 1\nN = Type 0\nq : N → N\nq = {body}\n");
    for body in [
        "λ p. p",
        "λ p .\n  p",
        "λ p.{- c -} p",
        "λ p.{--}p",
        "λ p.\n  p",
    ] {
        load(&id(body)).unwrap_or_else(|e| panic!("{body}: {e}"));
    }
    for body in [
        "λ p .p",
        "λ p.(p)",
        "λ p.λ r. r",
        "λ p.?",
        "λ p.{a : N}",
        "λ p.[]",
        "λ p..",
    ] {
        let src = id(body);
        let e = load(&src).err().unwrap_or_else(|| panic!("{body}: loaded"));
        assert_eq!(e.kind, FrontErrorKind::Parse, "{body}: {e}");
        assert!(
            e.message
                .starts_with("a dot must be followed by white space"),
            "{body}: {e}"
        );
        assert_eq!(e.span.map(|s| s.0), src.find('.'), "{body}: {e}");
    }
    // likewise before a quoted field's name: `p."snd"` is the projection, `p ."snd"` is not
    let proj = |p: &str| {
        format!("R : Type 1\nR = {{fst : Type 0; snd : Type 0}}\nq : R → Type 0\nq = λ p. {p}\n")
    };
    load(&proj("p.\"snd\"")).unwrap();
    load(&proj("p.snd")).unwrap();
    for p in ["p .\"snd\"", "p .snd", "p. \"snd\""] {
        assert_eq!(kind(&proj(p)).0, FrontErrorKind::Parse, "{p}");
    }
    // what parts a projection's dot from its term is white space right before the dot: a comment
    // that touches the dot does not
    load(&proj("p {- c -}.snd")).unwrap();
    // a dot that is the text's last character is a binder's: the parser then misses the body
    let e = load("q : Type 1\nq = λ p.").err().expect("no body");
    assert!(!e.message.starts_with("a dot must"), "{e}");
    // a `⟩` that touches the dot is no white space
    assert!(crate::lexer::lex("⟨i.⟩", 0, "⟨i.⟩".len()).is_err());
}

/// Print ∘ parse round trip: every definition of every accept fixture,
/// printed back from the kernel's terms (type and body) and loaded into a fresh session, is
/// accepted again and prints identically. Exercises the printer's precedence, naming and
/// level syntax against the parser's.
#[test]
fn printed_definitions_reparse_and_recheck() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/accept");
    let mut files = Vec::new();
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out)
            } else if p.extension().is_some_and(|x| x == "antt") {
                out.push(p)
            }
        }
    }
    walk(&root, &mut files);
    assert!(!files.is_empty());
    for path in files {
        let src = std::fs::read_to_string(&path).unwrap();
        let first = load(&src).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let reprint = |s: &Session| s.print_all(StackBudget::UNLIMITED).unwrap();
        let text1 = reprint(&first);
        let second = load(&text1).unwrap_or_else(|e| {
            panic!(
                "{}: reprint does not load: {e}\n---\n{text1}",
                path.display()
            )
        });
        let text2 = reprint(&second);
        assert_eq!(
            text1,
            text2,
            "{}: printing is not stable under reparse",
            path.display()
        );
    }
}

/// Corners of the text layer, pinned.
#[test]
fn grouped_binders_weaken_the_shared_domain() {
    // (A B : A) → … : B's domain is the OUTER A (here: Type 0), not the binder A just introduced
    let s = load("A : Type 1\nA = Type 0\n\nf : (A B : A) → Type 0\nf = λ x y. x\n").unwrap();
    // both domains are the outer A (printed as arrows since neither binder is used)
    assert_eq!(
        s.type_of("f", StackBudget::UNLIMITED).unwrap(),
        "A → A → Type 0"
    );
    // and when the binders are used: (A' B : A) → … prints with the outer A intact
    let s = load(
        "A : Type 1
A = Type 0

P : A → A → Type 2
P = λ a b. Type 1

g : (a b : A) → P a b
g = λ a b. Type 0
",
    )
    .unwrap();
    assert_eq!(
        s.type_of("g", StackBudget::UNLIMITED).unwrap(),
        "(a : A) → (b : A) → P a b"
    );
    // and a later binder of the group cannot see an earlier one
    assert_eq!(
        kind("g : (x y : x) → Type 0\ng = λ a b. Type 0\n").0,
        FrontErrorKind::UnboundName
    );
}

/// Groups nested in one another's types double the reading at each level. The reader stops at the step limit, before the kernel is asked.
#[test]
fn a_nest_of_binder_groups_meets_the_step_limit() {
    use antt_terms::{Globals, store::Limits};
    let read = |levels: usize| {
        let nest = (0..levels).fold("Type 0".to_string(), |t, _| format!("(a b : {t}) → Type 0"));
        let limits = Limits::on(StackBudget::UNLIMITED).with_max_steps(100_000);
        let mut s = opened(Globals::with_limits(limits));
        s.load(&format!("T : Type 1\nT = {nest}\n")).map(|_| ())
    };
    assert!(read(8).is_ok());
    let e = read(18).expect_err("refused");
    let steps = Some(antt_terms::store::Resource::Steps);
    assert_eq!((e.kind, e.limit), (FrontErrorKind::ResourceLimit, steps));
}

/// Block comments nest, and the lexer and the cut into declarations agree on where one ends.
#[test]
fn block_comments_nest() {
    use crate::lexer::{block_comment_end, blocks, lex_with_comments};
    for (src, end) in [
        ("{--}", Some(4)),
        ("{- a -} b", Some(7)),
        ("{- {- -} -} b", Some(11)),
        ("{-{--}-}", Some(8)),
        ("{- ℕ {- ℕ -} ℕ -}-}", Some(23)),
        // an opener uses up its two characters, at any depth
        ("{-}", None),
        ("{-{-}-}", None),
        ("{- {- -}", None),
        ("{-", None),
    ] {
        assert_eq!(block_comment_end(src, 0), end, "{src:?}");
        match end {
            Some(end) => {
                let comments = lex_with_comments(src, 0, end).unwrap().comments;
                assert_eq!(
                    comments
                        .iter()
                        .map(|c| (c.start, c.end))
                        .collect::<Vec<_>>(),
                    [(0, end)],
                    "{src:?}"
                );
            }
            None => {
                let e = lex_with_comments(src, 0, src.len()).err().expect("lexed");
                assert_eq!(
                    (e.kind, e.pos),
                    (FrontErrorKind::Parse, Some((1, 1))),
                    "{src:?}"
                );
            }
        }
    }
    // an unindented line inside the outer comment, after the inner one has closed, starts nothing
    let src =
        "a : Type 1\na = Type 0\n{- {- -}\nb : Type 1\nb = Type 0\n-- -}\nc : Type 1\nc = a\n";
    let starts: Vec<usize> = blocks(src).iter().map(|b| b.0).collect();
    assert_eq!(
        starts,
        ["a :", "a =", "c :", "c ="].map(|line| src.find(line).unwrap())
    );
    let s = load(src).unwrap();
    assert_eq!(s.items().len(), 2);
    assert!(s.globals().lookup("b").is_none());
    // code resumes on the line where the outer comment closes
    let s = load("{- {- -}\n-} -- c\nU : Type 1\nU = {- {- -} -} Type 0\n").unwrap();
    assert_eq!(s.items().len(), 1);
}

/// The cut into declarations and the lexer read a text alike. A declaration starts at each token
/// that begins a line, and nowhere else; and read piece by piece (what stands before the first
/// declaration, then each declaration), a text gives the tokens, the comments and the error that it
/// gives read in one go. Held of every text up to a length over five small alphabets: the three
/// characters comments are made of, the newline and a letter; those and the space; those and the
/// double quote; and what else can stand before a `--` or a `{-`: a numbered hole (there with no
/// `}`, so no comment closes), a dot. The two share one walk ([`crate::lexer::piece`]), so this guards
/// against a second scanner coming back; what pins the walk itself are the examples below, the
/// fixtures and the reference checker.
#[test]
fn the_cut_into_declarations_divides_no_comment() {
    use crate::lexer::{blocks, lex_with_comments};
    fn walk(alphabet: &[char], left: usize, text: &mut String, check: &mut impl FnMut(&str)) {
        check(text);
        if left > 0 {
            for &c in alphabet {
                text.push(c);
                walk(alphabet, left - 1, text, check);
                text.pop();
            }
        }
    }
    let mut check = |src: &str| {
        let starts: Vec<usize> = blocks(src).iter().map(|b| b.0).collect();
        let mut bounds = vec![0];
        bounds.extend(&starts);
        bounds.push(src.len());
        let (mut tokens, mut comments, mut error) = (Vec::new(), Vec::new(), None);
        for piece in bounds.windows(2) {
            match lex_with_comments(src, piece[0], piece[1]) {
                Ok(lexed) => {
                    tokens.extend(lexed.tokens);
                    comments.extend(lexed.comments.iter().map(|c| (c.start, c.end)));
                }
                Err(e) => {
                    error = Some((e.pos, e.message));
                    break;
                }
            }
        }
        match lex_with_comments(src, 0, src.len()) {
            Ok(whole) => {
                assert_eq!(error, None, "{src:?}");
                let begin_a_line: Vec<usize> = (whole.tokens.iter().map(|t| t.1.start))
                    .filter(|&at| at == 0 || src.as_bytes()[at - 1] == b'\n')
                    .collect();
                assert_eq!(starts, begin_a_line, "{src:?}");
                assert_eq!(tokens, whole.tokens, "{src:?}");
                let whole: Vec<_> = whole.comments.iter().map(|c| (c.start, c.end)).collect();
                assert_eq!(comments, whole, "{src:?}");
            }
            // (of an unclosed quote the message says whether another quote follows in the text
            // read, which is less of it piece by piece: the place is the same)
            Err(e) if e.message.contains("quoted name") => {
                assert_eq!(error.map(|e| e.0), Some(e.pos), "{src:?}");
            }
            Err(e) => assert_eq!(error, Some((e.pos, e.message)), "{src:?}"),
        }
    };
    for (alphabet, length) in [
        ("{-}\na", 9),
        ("{-}\n a", 7),
        ("{-}\n\"a", 7),
        ("{-\n?0", 8),
        ("{-}\n.", 9),
    ] {
        let alphabet: Vec<char> = alphabet.chars().collect();
        walk(&alphabet, length, &mut String::new(), &mut check);
    }
}

/// The cut and the lexer are linear in a line's length. antt's printer writes a whole body on one
/// line with every qualified name quoted (a file has a line of 122 MB with 5.8 million
/// of them), so nothing may look ahead to the line's end at each token. At a cost quadratic in the
/// line this text, one line of 9.6 MB, takes minutes; at a linear one it takes no time to speak of
/// (no time is asserted: a timing under load proves nothing, a test that takes minutes is seen).
#[test]
fn one_long_line_of_quoted_names_is_read_in_linear_time() {
    use crate::lexer::{blocks, lex};
    let names = 400_000;
    let src = format!("U = {}\n", "\"Core.Path.refl\" x.f ?0 ".repeat(names));
    assert_eq!(blocks(&src).len(), 1);
    assert_eq!(lex(&src, 0, src.len()).unwrap().len(), 2 + 4 * names);
}

/// A `--` or a `{-` opens a comment where a token could start: not inside a quoted name, a word or a
/// projection, and right after a numbered hole. The line-by-line scan that the cut used
/// read each of these texts otherwise than the lexer.
#[test]
fn a_comment_starts_where_the_lexer_says() {
    use crate::lexer::blocks;
    let starts = |src: &str| -> Vec<usize> { blocks(src).iter().map(|b| b.0).collect() };
    // a quoted name that holds an opener: the line below starts a declaration
    let src = "u = k \"{-\"\na -- -}\n";
    assert_eq!(starts(src), [0, src.find("a --").unwrap()]);
    let src = "data \"{-\" : Type 0 where\nthm : \"{-\"\n";
    assert_eq!(starts(src), [0, src.find("thm").unwrap()]);
    assert_eq!(kind(src).0, FrontErrorKind::Parse);
    // a quoted `--` is no comment: the block comment after it is one, over two lines
    let s = load("U : Type 0 → Type 0\nU = λ \"--\". \"--\" {- a\nb -}\n").unwrap();
    assert_eq!(s.items().len(), 1);
    let src = "U = \"--\" {- a\nb -}\n";
    assert_eq!(starts(src), [0]);
    // after a numbered hole a `--` starts a comment, so the `{-` behind it opens nothing
    let src = "f = ?0-- {-\ng : Type 1\n";
    assert_eq!(starts(src), [0, src.find("g :").unwrap()]);
    // a projection `.--` is a token: the `{-` after it opens a comment
    let src = "x = a.-- {- c\ny\n-}\n";
    assert_eq!(starts(src), [0]);
    // the editor's scan of a declaration that does not lex (the number is too large) finds the
    // comment that is there, and none in the quoted name
    let pool = crate::Pool::new(0);
    let comments = |src: &str| -> Vec<(u32, u32)> {
        use antt_ide::Analysis;
        (crate::ide::analyze(src, &pool, antt_terms::StackBudget::UNLIMITED, &opened)
            .tokens()
            .iter())
        .map(|t| (t.span.start, t.span.end))
        .collect()
    };
    assert_eq!(comments("U = \"--\" 99999999999\n"), []);
    assert_eq!(comments("U = \"{-\" 99999999999 -- c\n"), [(21, 25)]);
}

/// A parameter `_` binds nothing, so it does not hide a sort `_` in a constructor's type. No text can name such a parameter, so the declaration can have no
/// constructor: both words of `_ _` are the sort, and what is refused is the argument, not the head.
#[test]
fn a_parameter_underscore_does_not_hide_a_sort_underscore() {
    let (_, msg) = rejection("data _ (_ : Type 0) : Type 0 where\n  c : _ _\n");
    assert!(msg.contains("applied to its parameters unchanged"), "{msg}");
    load("data _ (_ : Type 0) : Type 0 where\n").unwrap();
}

/// A number has one spelling, wherever it stands: `0`, or digits that do not begin with `0`, within 32 bits (docs/listing.md, "A number has one spelling too").
/// Any other word of digits alone is a lexical error, and its words say what to write. (`07` was the number 7 at a label, and after a dot the
/// label of those characters.)
#[test]
fn a_number_has_one_spelling() {
    let at = |t: &str| format!("T : Type 1\nT = {t}\n");
    for (src, said) in [
        (
            at("{07 : Type 0}"),
            "the number 07 begins with a zero: write `7`. For a name with these digits, write `\"07\"`",
        ),
        (
            at("{00 : Type 0}"),
            "the number 00 begins with a zero: write `0`",
        ),
        (
            at("(r : {7 : Type 0}) → r.07"),
            "the number 07 begins with a zero",
        ),
        (
            at("(r : {\"07\" : Type 0}) → r.07"),
            "the number 07 begins with a zero",
        ),
        (
            at("(r : {\"4294967296\" : Type 0}) → r.4294967296"),
            "the number 4294967296 is too large: a number is less than 4294967296. For a name with these digits, write `\"4294967296\"`",
        ),
        (
            at("{4294967296 : Type 0}"),
            "the number 4294967296 is too large",
        ),
        // (no number is proposed that is itself too large)
        (
            at("{04294967296 : Type 0}"),
            "the number 04294967296 begins with a zero, and is too large: a number is less than 4294967296. For a name with these digits, write `\"04294967296\"`",
        ),
        (at("Type 01"), "the number 01 begins with a zero"),
        (
            "T {α} : Type (α + 01)\nT = Type α\n".to_string(),
            "the number 01 begins with a zero",
        ),
        (
            "u : (A : Type 0) → A → A\nu = λ A x. coe 00 1 (i. A) x\n".to_string(),
            "the number 00 begins with a zero",
        ),
        (
            "data D : Type 0 where\n  \"07\" : D\n\nd : D\nd = D.07\n".to_string(),
            "the number 07 begins with a zero",
        ),
    ] {
        let (k, msg) = rejection(&src);
        assert_eq!(k, FrontErrorKind::Parse, "{src}");
        assert!(msg.contains(said), "{src}: {msg}");
    }
    // the error stands at the first digit, after a dot too
    assert_eq!(kind("T : Type 1\nT = {07 : Type 0}\n").1, Some((2, 6)));
    assert_eq!(kind("f : Type 1\nf = (r : {}) → r.07\n").1, Some((2, 18)));
    for src in [
        at("{0 : Type 0; 7 : Type 0; 10 : Type 0; 4294967295 : Type 0}"),
        at(
            "(r : {0 : Type 0; 10 : Type 0; 4294967295 : Type 0}) → {a : r.0; b : r.10; c : r.4294967295}",
        ),
        at(
            "(r : {\"07\" : Type 0; \"4294967296\" : Type 0}) → {a : r.\"07\"; b : r.\"4294967296\"}",
        ),
        // (a word after a dot is kept as it is written, and one that only begins with digits is no number)
        at("(r : {\"in\" : Type 0; \"07a\" : Type 0}) → {a : r.in; b : r.07a}"),
        "data D : Type 0 where\n  \"07\" : D\n\nd : D\nd = D.\"07\"\n".to_string(),
    ] {
        load(&src).unwrap_or_else(|e| panic!("{src}: {}", e.message));
    }
}

#[test]
fn comments_and_reserved_words() {
    // "{-" inside a line comment does not open a block comment
    let s = load("-- a {- in a line comment\nU : Type 1\nU = Type 0\n").unwrap();
    assert_eq!(s.items().len(), 1);
    // "{--" is a block comment even though it contains "--"
    let s = load("{-- block --}\nU : Type 1\nU = Type 0\n").unwrap();
    assert_eq!(s.items().len(), 1);
    // reserved words, duplicate level parameters
    assert_eq!(
        kind("data : Type 1\ndata = Type 0\n").0,
        FrontErrorKind::Parse
    );
    assert_eq!(
        kind("d {α α} : Type 1\nd = Type 0\n").0,
        FrontErrorKind::Parse
    );
    // `_` is a name that a definition or a symbol can have
    let s = load("_ : Type 1\n_ = Type 0\n\nu : Type 1\nu = _\n").unwrap();
    assert!(s.globals().lookup("_").is_some());
    load("symbol _\n").unwrap();
    // no level parameters, no braces: on a definition, a data declaration and a record alike
    for src in [
        "x {} : Type 1\nx = Type 0\n",
        "data P {} : Type 0 where\n  p : P\n",
        "record R {} : Type 0 where\n",
    ] {
        let (k, msg) = rejection(src);
        assert_eq!(k, FrontErrorKind::Parse, "{src:?}");
        assert!(msg.contains("omit the braces"), "{src:?}: {msg}");
    }
    // inside its declaration a sort stands at the declaration's own levels, compared by value
    let w = |levels: &str| {
        format!("data W {{ℓ}} (A : Type ℓ) : Type ℓ where\n  sup : A → W {levels} A → W A\n")
    };
    for own in ["", "{ℓ}", "{ℓ ⊔ 0}", "{ℓ ⊔ ℓ}", "{(ℓ) + 0}"] {
        load(&w(own)).unwrap_or_else(|e| panic!("{own}: {}", e.message));
    }
    let invalid = FrontErrorKind::Kernel(ErrorKind::InvalidSignature);
    for (other, k) in [
        ("{ℓ + 1}", invalid),
        ("{0}", invalid),
        ("{ℓ ⊔ 1}", invalid),
        ("{ℓ, ℓ}", invalid),
        ("{κ}", FrontErrorKind::UnboundName),
    ] {
        assert_eq!(kind(&w(other)).0, k, "{other}");
    }
    // '+' inside a name is part of the name; as a level operator it stands alone
    let s =
        load("+-comm : Type 1\n+-comm = Type 0\nu {α} : Type (α + 2)\nu = Type (α + 1)\n").unwrap();
    assert!(s.globals().lookup("+-comm").is_some());
    assert_eq!(
        kind("v {α} : Type (α+2)\nv = Type 0\n").0,
        FrontErrorKind::UnboundName
    ); // `α+2` is one name
    // numbered holes lex
    assert_eq!(
        kind("h : Type 1\nh = ?3\n").0,
        FrontErrorKind::Kernel(ErrorKind::MetaInKernel)
    );
}

#[test]
fn ascription_can_head_an_application() {
    let s = load("Nat : Type 1\nNat = (N : Type 0) → (N → N) → N → N\nidN : Nat → Nat\nidN = λ n. the (Nat → Nat) (λ m. m) n\n").unwrap();
    assert_eq!(s.items().len(), 2);
}

const NAT: &str = "\
data ℕ : Type 0 where
  zero : ℕ
  suc  : ℕ → ℕ

add : ℕ → ℕ → ℕ
add = λ m n. elim ℕ {0} (λ _. ℕ) n (λ k ih. suc ih) m

two : ℕ
two = suc (suc zero)

four : ℕ
four = add two two
";

/// One pool serving several sessions at once, load after load (`pool.rs`): callers on
/// different threads take turns, every load ends, and what each session admits is what it
/// admits alone — the property the language server (one pool for every document) and the
/// parallel oracle (pools reused across the corpus) rely on.
#[test]
fn a_pool_serves_many_sessions_in_turn() {
    use crate::{Pool, Schedule};
    let pool = Pool::new(3);
    let alone = |src: &str| {
        load(src)
            .map(|s| s.print_all(StackBudget::UNLIMITED).unwrap())
            .map_err(|e| e.message)
    };
    let expected = [alone(CHURCH), alone(NAT), alone("x : Type 0\nx = x x\n")];
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|t| {
                let (pool, expected) = (&pool, &expected);
                std::thread::Builder::new()
                    .stack_size(antt_terms::STACK_BYTES)
                    .spawn_scoped(scope, move || {
                        for round in 0..12 {
                            let k = (t + round) % 3;
                            let src = [CHURCH, NAT, "x : Type 0\nx = x x\n"][k];
                            let mut s = session(antt_terms::StackBudget::UNLIMITED);
                            let got = s
                                .load_on(src, pool, Schedule::Fifo)
                                .map(|_| s.print_all(StackBudget::UNLIMITED).unwrap())
                                .map_err(|e| e.message);
                            assert_eq!(got, expected[k], "thread {t}, round {round}");
                        }
                    })
                    .expect("spawn")
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    });
}

/// The pool starts threads only for work that can pay for them (`pool.rs`, `THREAD_START_MICROS`):
/// a file whose items form a chain never has two items ready at once and starts none, however
/// large the pool; a file with many independent non-trivial items starts some, and never more
/// than the pool's size.
#[test]
fn helper_threads_start_only_for_parallel_slack() {
    use crate::{Pool, Schedule};
    use std::fmt::Write as _;
    antt_terms::with_large_stack(|_| {
        let mut chain = String::from("d0 : Type 1\nd0 = Type 0\n");
        for k in 1..200 {
            writeln!(chain, "d{k} : Type 1\nd{k} = d{}", k - 1).unwrap();
        }
        let pool = Pool::new(4);
        session(antt_terms::StackBudget::UNLIMITED)
            .load_on(&chain, &pool, Schedule::Fifo)
            .expect("the chain checks");
        assert_eq!(pool.started(), 0, "a chain has no parallel slack");

        // 64 independent lemmas each holding by computing 32 + 32 in unary: far more than a
        // thread's price of checking in any build, so the pool must start helpers — and no more
        // than its size
        fn numeral(n: usize) -> String {
            (0..n).fold("zero".to_owned(), |s, _| format!("suc ({s})"))
        }
        let mut wide = String::from(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc  : ℕ → ℕ\n\nadd : ℕ → ℕ → ℕ\nadd = λ m n. elim ℕ {0} (λ _. ℕ) n (λ _ ih. suc ih) m\n\n",
        );
        let (lhs, rhs) = (
            format!("add ({}) ({})", numeral(32), numeral(32)),
            numeral(64),
        );
        for k in 0..64 {
            writeln!(
                wide,
                "step{k} : Path ℕ ({lhs}) ({rhs})\nstep{k} = ⟨i⟩ {rhs}\n"
            )
            .unwrap();
        }
        session(antt_terms::StackBudget::UNLIMITED)
            .load_on(&wide, &pool, Schedule::Fifo)
            .expect("the wide file checks");
        // at least one thread is earned after 100 µs of checking on any machine; how many of
        // the four depends on how fast this machine checks, never more than the pool's size
        assert!(
            (1..=4).contains(&pool.started()),
            "64 independent lemmas should start helpers, within the pool's size (started {})",
            pool.started()
        );
        // and they are kept: a second wide load starts no more than the size allows
        session(antt_terms::StackBudget::UNLIMITED)
            .load_on(&wide, &pool, Schedule::Fifo)
            .expect("again");
        assert!(pool.started() <= 4);
    });
}

#[test]
fn data_declarations_parse_and_install() {
    let s = load(NAT).unwrap();
    assert_eq!(
        s.type_of("add", StackBudget::UNLIMITED).unwrap(),
        "ℕ → ℕ → ℕ"
    );
    // parameters, a level, an infinitary field; the eliminator's type is derived and printable
    let s = load(
        "data List {α} (A : Type α) : Type α where
  nil  : List A
  cons : A → List A → List A

data W (S : Type 0) (P : S → Type 0) : Type 0 where
  sup : (s : S) → (P s → W S P) → W S P

length {α} : (A : Type α) → List {α} A → List {α} A
length = λ A xs. elim List {α, α} A (λ _. List {α} A) nil (λ x xs ih. cons x ih) xs
",
    )
    .unwrap();
    assert_eq!(s.globals().datas().len(), 2);
    // errors: a non-positive occurrence cannot even be written; under-applied constructor; bad target
    let (k, _) = kind("data Bad : Type 0 where\n  lam : (Bad → Bad) → Bad\n");
    assert_eq!(k, FrontErrorKind::NotStrictlyPositive);
    // shadowing a parameter makes the target an index (refused), and a mutual block works
    assert_eq!(
        kind("data T (A : Type 1) : Type 1 where\n  c : (A : Type 0) → T A\n").0,
        FrontErrorKind::Parse
    );
    let s = load("data Even | Odd : Type 0 where\n  ezero : Even\n  esuc : Odd → Even\n  osuc : Even → Odd\n").unwrap();
    assert_eq!(s.globals().datas().get(0).unwrap().sorts.len(), 2);
    assert_eq!(
        kind(&(NAT.to_string() + "f : ℕ → ℕ\nf = suc\n")).0,
        FrontErrorKind::Parse
    );
    assert_eq!(
        kind("data T (A : Type 0) : Type 0 where\n  mk : T (T A)\n").0,
        FrontErrorKind::Parse
    );
    assert_eq!(
        kind("data U (A : Type 0) : Type 0 where\n  big : Type 0 → U A\n").0,
        FrontErrorKind::Kernel(ErrorKind::InvalidSignature)
    );
    // an index telescope after the colon: installed with its length recorded, printed back with
    // the telescope, and each constructor's target carrying its index terms
    let vec = NAT.to_string()
        + "data Vec (A : Type 0) : (n : ℕ) → Type 0 where
  vnil  : Vec A zero
  vcons : (m : ℕ) → A → Vec A m → Vec A (suc m)
";
    let s = load(&vec).unwrap();
    let d = s.globals().datas().get(1).unwrap();
    assert_eq!(d.sorts[0].nindices, 1);
    let printed = s.print_data(d.id, StackBudget::UNLIMITED).unwrap().unwrap();
    assert!(
        printed.starts_with("data Vec (A : Type 0) : ℕ → Type 0 where\n  vnil : Vec A zero\n"),
        "{printed}"
    );
    assert!(
        printed.contains("  vcons : (m : ℕ) → A → Vec A m → Vec A (suc m)\n"),
        "{printed}"
    );
    // the declared type must end in a universe; a record takes no indices; a target short of
    // its index and a sort inside an index term are refused before the kernel is asked
    assert_eq!(kind("data D : ℕ where\n").0, FrontErrorKind::UnboundName);
    assert_eq!(
        kind(&(NAT.to_string() + "data D : ℕ where\n  d : D\n")).0,
        FrontErrorKind::Parse
    );
    assert_eq!(
        kind(&(NAT.to_string() + "record R : ℕ → Type 0 where\n  f : ℕ\n")).0,
        FrontErrorKind::Parse
    );
    assert_eq!(
        kind(&(NAT.to_string() + "data F : ℕ → Type 0 where\n  f : F\n")).0,
        FrontErrorKind::Parse
    );
    assert_eq!(
        kind(&(NAT.to_string() + "data F : Type 0 → Type 1 where\n  f : F (F ℕ)\n")).0,
        FrontErrorKind::NotStrictlyPositive
    );
    // the kernel's own refusals come through with their kinds
    assert_eq!(
        kind(&(vec + "v : Vec ℕ (suc zero)\nv = vnil\n")).0,
        FrontErrorKind::Kernel(ErrorKind::IndexMismatch)
    );
}

/// Numeric field names: the surface language's anonymous Σ-types elaborate to records with
/// fields 0, 1, 2, …; the core format accepts them in braces types, literals and projections (a
/// numeric field cannot be referred to by name inside a braces telescope — a numeral there is an
/// interval endpoint; the `×` form below is how dependency is written), and prints the type as `×`.
#[test]
fn numeric_field_names() {
    let s = load("U : Type 1\nU = Type 0\n\npair : {0 : Type 1; 1 : Type 1}\npair = record {0 = Type 0; 1 = U}\n\nfst : Type 1\nfst = pair.0\n\nf : {0 : Type 1; snd : Type 1} → Type 1\nf = λ p. p.snd\n").unwrap();
    assert_eq!(body(&s, "fst"), "pair.0");
    assert_eq!(
        s.type_of("pair", StackBudget::UNLIMITED).unwrap(),
        "Type 1 × Type 1"
    );
}

/// `×`: the positional record type — fields `0`, `1`, … with binders for dependency, flat
/// n-ary (`A × B × C` is one three-field type, `A × (B × C)` a different one), tighter
/// than `→`; `{0 : A; 1 : B}` written with braces is the same term and prints as `×`, while a
/// telescope whose names are not exactly `0 … n-1` keeps its braces. Printed types re-parse to
/// the same term (the round-trip property `antt print` relies on).
#[test]
fn sigma_notation() {
    let src = "\
IsContr' {α} : (A : Type α) → Type α
IsContr' = λ A. (c : A) × ((y : A) → Path A y c)

Triple : Type 1
Triple = Type 0 × Type 0 × Type 0

Nested : Type 1
Nested = Type 0 × (Type 0 × Type 0)

Fn : Type 1
Fn = Type 0 × Type 0 → Type 0

braces : Type 1
braces = {0 : Type 0; 1 : Type 0}

mixed : Type 1
mixed = {0 : Type 0; snd : Type 0}

third : Triple → Type 0
third = λ t. t.2

center {α} : (A : Type α) → IsContr' {α} A → A
center = λ A c. c.0
";
    let s = load(src).unwrap();
    assert_eq!(
        body(&s, "IsContr'"),
        "λ A. (x : A) × ((y : A) → Path A y x)"
    );
    assert_eq!(body(&s, "Triple"), "Type 0 × Type 0 × Type 0");
    assert_eq!(body(&s, "Nested"), "Type 0 × (Type 0 × Type 0)");
    assert_eq!(body(&s, "Fn"), "(Type 0 × Type 0) → Type 0");
    assert_eq!(body(&s, "braces"), "Type 0 × Type 0");
    assert_eq!(body(&s, "mixed"), "{0 : Type 0; snd : Type 0}");
    // flat versus nested are different types
    assert_eq!(
        kind("T : Type 1\nT = Type 0 × Type 0 × Type 0\n\nN : Type 1\nN = Type 0 × (Type 0 × Type 0)\n\nf : T → N\nf = λ t. t\n").0,
        FrontErrorKind::Kernel(ErrorKind::TypeMismatch)
    );
    // a component binds one name, in its own parentheses
    assert_eq!(
        kind("P : Type 1\nP = (A B : Type 0) × A\n").0,
        FrontErrorKind::Parse
    );
    assert_eq!(
        kind("P : Type 1\nP = (A : Type 0) (B : Type 0) × A\n").0,
        FrontErrorKind::Parse
    );
    // a component binder shadows an outer binder inside the chain and is gone after it: the
    // codomain's `a` is the outer one
    let s2 = load("f : Type 1 → Type 2\nf = λ a. (a : Type 0) × (b : a) × Type 1 → a\n").unwrap();
    assert_eq!(body(&s2, "f"), "λ a. ((x : Type 0) × x × Type 1) → a");
    // `×` is a token, no longer an identifier character
    assert_eq!(kind("× : Type 1\n× = Type 0\n").0, FrontErrorKind::Parse);
    // printed back, the file re-loads and prints identically
    let text = s.print_all(StackBudget::UNLIMITED).unwrap();
    assert_eq!(
        load(&text)
            .unwrap()
            .print_all(StackBudget::UNLIMITED)
            .unwrap(),
        text
    );
    // the component binder is in scope in later components only, never in an arrow's codomain …
    assert_eq!(
        kind("T : Type 1\nT = (a : Type 0) × a → a\n").0,
        FrontErrorKind::UnboundName
    );
    // … and a NAMED last component followed by `→` — the Agda habit `(c : A) × (y : A) → P y`,
    // which would be a function out of the pair with `y` binding nothing — is refused outright
    let (k, msg) = rejection("T : Type 1\nT = (c : Type 0) × (y : Type 0) → y\n");
    assert_eq!(k, FrontErrorKind::Parse);
    assert!(msg.contains("parenthesize the function type"), "{msg}");
}

/// The printer's side of `×`: fresh binder names avoid what the component types mention (an
/// outer variable, an earlier definition), a component is named only when a later one uses it
/// (the middle of three here is not), a nested positional type inside a named component, and
/// the shapes that are NOT positional (one numeric field; numerals out of order or with a gap)
/// keep their braces. Each printed form is re-loaded and must print identically.
#[test]
fn sigma_printing_round_trips() {
    let src = "\
x : Type 2
x = Type 1

outer : Type 1 → Type 2
outer = λ x. (y : Type 1) × (x → y) × Type 1

mentionsDef : Type 2
mentionsDef = (a : Type 1) × (x → a)

gap : Type 1
gap = (a : Type 0) × Type 0 × (a → a)

nested : Type 1
nested = (p : (a : Type 0) × a) × (q : Type 0 × Type 0) × (p.0 → q.1)

one : Type 1
one = {0 : Type 0}

swapped : Type 1
swapped = {1 : Type 0; 0 : Type 0}

skipped : Type 1
skipped = {0 : Type 0; 2 : Type 0}

signed : Type 1
signed = {+0 : Type 0; +1 : Type 0}

threeDeep : Type 1
threeDeep = (A : Type 0) × (B : A → Type 0) × ((a : A) → B a)

inLet : Type 1
inLet = let P : Type 2 = (A : Type 1) × A in Type 0
";
    let s = load(src).unwrap();
    let text = s.print_all(StackBudget::UNLIMITED).unwrap();
    // the definitions as printed (not their normal forms, which would unfold `x`)
    for line in [
        "outer = λ x. (x' : Type 1) × (x → x') × Type 1",
        "mentionsDef = (x' : Type 1) × (x → x')",
        "gap = (x : Type 0) × Type 0 × (x → x)",
        "nested = (x : (x : Type 0) × x) × (x' : Type 0 × Type 0) × (x.0 → x'.1)",
        "one = {0 : Type 0}",
        "swapped = {1 : Type 0; 0 : Type 0}",
        "skipped = {0 : Type 0; 2 : Type 0}",
        "signed = {+0 : Type 0; +1 : Type 0}",
        "threeDeep = (x : Type 0) × (x' : x → Type 0) × ((a : x) → x' a)",
        "inLet = let P : Type 2 = (x : Type 1) × x in Type 0",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in:\n{text}"
        );
    }
    assert_eq!(
        load(&text)
            .unwrap()
            .print_all(StackBudget::UNLIMITED)
            .unwrap(),
        text
    );
}

#[test]
fn record_declarations() {
    let s = load("record Pair (A : Type 0) (B : A → Type 0) : Type 0 where\n  fst : A\n  snd : B fst\n\nU : Type 1\nU = Type 0\n").unwrap();
    assert_eq!(s.globals().records().len(), 1);
    // printed back and re-loadable
    let text = s.print_all(StackBudget::UNLIMITED).unwrap();
    assert!(
        text.starts_with(
            "record Pair (A : Type 0) (B : A → Type 0) : Type 0 where\n  fst : A\n  snd : B fst\n"
        ),
        "{text}"
    );
    assert!(load(&text).is_ok());
    // a record literal at a declared type needs the type's own fields, in order
    let (k, _) = kind("record R : Type 1 where\n  a : Type 0\n\nr : R\nr = record {b = Type 0}\n");
    assert_eq!(k, FrontErrorKind::Kernel(ErrorKind::FieldMismatch));
    // distinct names: a duplicated parameter, and a field named like a parameter, are refused
    // (so a printed declaration always reads back)
    assert_eq!(
        kind("record D (A : Type 0) (A : Type 0) : Type 0 where\n  f : A\n").0,
        FrontErrorKind::Kernel(ErrorKind::InvalidSignature)
    );
    assert_eq!(
        kind("record S (A : Type 0) : Type 1 where\n  A : Type 0\n  f : A\n").0,
        FrontErrorKind::Kernel(ErrorKind::InvalidSignature)
    );
}

/// Per-item admission timings and what each admission read, by name (`antt check --timings`;
/// the workload's numbers come from here): one entry per admitted item in file order; a proof by computation looks
/// through bodies, a definition checked against a declared type only reads interfaces.
#[test]
fn admission_timings_are_recorded() {
    let s = load("data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ntwo : ℕ\ntwo = suc (suc zero)\n\nadd : ℕ → ℕ → ℕ\nadd = λ m n. elim ℕ {0} (λ _. ℕ) n (λ k ih. suc ih) m\n\nfour : ℕ\nfour = add two two\n\nEqN : ℕ → ℕ → Type 1\nEqN = λ m n. (P : ℕ → Type 0) → P m → P n\n\npf : EqN four (suc (suc (suc (suc zero))))\npf = λ P p. p\n").unwrap();
    let ts = s.timings();
    let names: Vec<&str> = ts.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["ℕ", "two", "add", "four", "EqN", "pf"]);
    let four = &ts[3];
    assert!(
        four.bodies.is_empty(),
        "checking `add two two ⇐ ℕ` unfolds nothing: {four:?}"
    );
    for dep in ["add", "two", "ℕ"] {
        assert!(
            four.interfaces.iter().any(|d| d == dep),
            "{dep} among {four:?}"
        );
    }
    let pf = &ts[5];
    for dep in ["four", "add", "two"] {
        assert!(
            pf.bodies.iter().any(|d| d == dep),
            "the proof by computation unfolds {dep}: {pf:?}"
        );
    }
    // every definition's check took steps, and the proof by computation, which evaluates `add two two` and
    // compares, took more than checking `four` against ℕ, which evaluates nothing.
    assert!(ts.iter().all(|t| t.steps > 0 || t.name == "ℕ"), "{ts:?}");
    assert!(pf.steps > 2 * four.steps, "{} vs {}", pf.steps, four.steps);
}

/// Every printer of a session goes as deep as what it prints, outside any task, and probes the budget
/// that its caller hands it. The text is loaded on the whole of a large stack. What is then asked for
/// on a budget of 2 MiB is refused if it holds the deep term, and printed if it does not.
#[test]
fn a_print_too_deep_for_the_budget_in_hand_is_refused() {
    let deep = (0..20_000).fold("zero".to_string(), |t, _| format!("suc ({t})"));
    let src = format!(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n\
         P : ℕ → Type 0\nP = λ n. ℕ\n\n\
         data D (x : P ({deep})) : Type 0 where\n  d : D x\n\n\
         record R (x : P ({deep})) : Type 0 where\n  f : ℕ\n\n\
         deep : P ({deep})\ndeep = zero\n"
    );
    antt_terms::with_large_stack(move |all| {
        let mut s = session(all);
        let loaded = s.load(&src).expect("1 GiB follows 20,000 levels");
        let small = StackBudget::at_thread_entry(2 * StackBudget::MARGIN);
        let stack_limit = |e: crate::refusal::Refusal| {
            let words = "its type is nested too deep to print on the 2 MiB of stack";
            (e.kind == ErrorKind::ResourceLimit) && e.message.starts_with(words)
        };
        for name in ["deep", "D", "d", "R"] {
            assert!(s.type_of_name(name, all).is_ok(), "{name}");
            assert!(
                s.type_of_name(name, small).is_err_and(stack_limit),
                "{name}"
            );
        }
        assert!(s.type_of("deep", small).is_err_and(stack_limit));
        assert_eq!(s.type_of("P", small).unwrap(), "ℕ → Type 0");
        assert_eq!(s.type_of_name("suc", small).unwrap(), "ℕ → ℕ");
        assert!(s.print_data(loaded.datas[0], small).unwrap().is_some());
        assert!(s.print_data(loaded.datas[1], small).is_err());
        assert!(s.print_record(loaded.records[0], small).is_err());
        assert!(crate::session::print_def(s.globals(), loaded.admitted[1], small).is_err());
        let first = s
            .print_all(small)
            .expect_err("`D` is the first that holds the deep term");
        assert!(
            first.message.starts_with("`D` is nested too deep to print"),
            "{first:?}"
        );
        assert!(s.print_all(all).unwrap().ends_with("deep = zero\n\n"));
    });
}

/// The parser's descent is as deep as the text's nesting and runs before anything in the kernel
/// could probe: a definition nested deeper than the thread's stack — here twenty thousand
/// parentheses on a 4 MiB thread; on the command's 1 GiB thread it takes about a million —
/// is refused with a located `ResourceLimit` error naming the stack, and does not overflow the
/// thread and abort the process, and the items before it are admitted. The same nesting is an
/// ordinary program on a larger stack: a depth the 4 MiB thread refuses is read, checked and
/// admitted on the 1 GiB one.
#[test]
fn a_term_nested_deeper_than_the_stack_is_refused_not_overflowed() {
    const STACK: usize = 4 << 20;
    fn src(depth: usize) -> String {
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nbefore : ℕ\nbefore = zero\n\ndeep : ℕ\ndeep = {}zero{}\n",
            "suc (".repeat(depth),
            ")".repeat(depth)
        )
    }
    let (err, admitted) = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            let stack = antt_terms::StackBudget::at_thread_entry(STACK);
            let mut s = session(stack);
            let err = s.load(&src(20_000)).expect_err("deep is refused");
            (err, s.globals().lookup("before").is_some())
        })
        .unwrap()
        .join()
        .expect("the thread ended normally: no stack overflow");
    assert_eq!(err.kind, FrontErrorKind::ResourceLimit, "{err}");
    assert!(
        err.message.contains("deep nesting") && err.message.contains("4 MiB of stack"),
        "{err}"
    );
    // located: on `deep = …`'s line (line 9), inside the parentheses
    assert_eq!(err.pos.map(|(l, _)| l), Some(9), "{err}");
    assert!(err.pos.map(|(_, c)| c).unwrap_or(0) > 10, "{err}");
    assert!(admitted, "the item before the refused one is admitted");
    // and the same program two hundred deep is fine there (an unoptimized test build spends
    // several KB of stack per nesting level), a quarter of a million deep fine on 1 GiB
    let shallow = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            let mut s = session(antt_terms::StackBudget::at_thread_entry(STACK));
            s.load(&src(200)).map(|_| ()).map_err(|e| e.to_string())
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(shallow, Ok(()));
    let deep_on_big = antt_terms::with_large_stack(|stack| {
        let mut s = session(stack);
        s.load(&src(250_000)).map(|_| ()).map_err(|e| e.to_string())
    });
    assert_eq!(deep_on_big, Ok(()));
}

#[test]
fn deep_parser_refusal_span_end_is_utf8_bounded() {
    const STACK: usize = 4 << 20;
    let src = format!("f : Type 1\nf = {}Type 0\n", "λ x. ".repeat(20_000));
    let (error, src) = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let stack = StackBudget::at_thread_entry(STACK);
            let mut s = session(stack);
            let error = s.load(&src).expect_err("deep nesting is refused");
            (error, src)
        })
        .unwrap()
        .join()
        .expect("the thread ended normally");
    assert_eq!(error.kind, FrontErrorKind::ResourceLimit, "{error}");
    let span = error.span.expect("a source span");
    assert!(
        src.is_char_boundary(span.0) && src.is_char_boundary(span.1),
        "{span:?}"
    );
    let c = src[span.0..]
        .chars()
        .next()
        .expect("the offending character");
    assert_eq!(span.1, span.0 + c.len_utf8(), "{span:?}: {c}");
}

/// A constructor whose type is ONE binder group of n names is read and derived in time linear
/// in n: the data-signature builder (`data::build_sig`'s `reindex`) and the kernel's derivation
/// (`data::derive`) must not rebuild, for every field they place, the level map of every
/// binder before it — quadratic, ≈4 s of reading and ≈1.5 s of deriving at 100,000 names. What is
/// timed is the session's preparation — reading, resolution and the kernel's derivation — not the
/// kernel's CHECK of the signature (whose own cost on such a telescope is a separate matter):
/// 5,000 vs 20,000 names may cost at most 8× (linear is 4×, such a rebuild ≈13×). The session times
/// it by the wall clock, so each is the least of seven runs, against a busy machine.
#[test]
fn a_wide_binder_group_is_read_and_derived_in_linear_time() {
    fn src(n: usize) -> String {
        let names: Vec<String> = (0..n).map(|i| format!("y{i}")).collect();
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata D : Type 0 where\n  c : ({} : ℕ) → D\n",
            names.join(" ")
        )
    }
    fn front(n: usize) -> std::time::Duration {
        antt_terms::with_large_stack(move |stack| {
            let s = src(n);
            let mut sess = session(stack);
            sess.load(&s).expect("admitted");
            sess.stats().preparing
        })
    }
    let (n, large_n) = (5_000, 20_000);
    let small = (0..7).map(|_| front(n)).min().expect("runs");
    let large = (0..7).map(|_| front(large_n)).min().expect("runs");
    assert!(
        large < small * 8,
        "[needs a calm machine] {n} names took {small:?} to prepare but {large_n} took {large:?} — more than 8×"
    );
}

/// The scope pass that lowers a parsed term to kernel terms recurses as deep as the term too,
/// and in MORE stack per level than the parser reads some shapes in (a nest of projections,
/// `((x).a).a`), so it probes on its own. Tested past the parser: a hundred thousand nested Π
/// built as syntax directly and resolved on a 4 MiB thread is a located `ResourceLimit` error,
/// not an overflow.
#[test]
fn the_scope_pass_refuses_a_term_nested_deeper_than_the_stack() {
    use crate::ast::{Raw, Span};
    use crate::scope::{Declared, NameEnv, Scope};
    const STACK: usize = 4 << 20;
    const DEPTH: usize = 100_000;
    let sp = Span { start: 0, end: 1 };
    // `(y : Type 0) → (y : Type 0) → … → Type 0`, DEPTH binders, built inside out (no recursion)
    let mut t = Raw::Type(crate::ast::RawLevel::Num(0), sp);
    for _ in 0..DEPTH {
        t = Raw::Pi(
            "y".into(),
            Box::new(Raw::Type(crate::ast::RawLevel::Num(0), sp)),
            Box::new(t),
            sp,
        );
    }
    let err = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(s, || {
                let stack = antt_terms::StackBudget::at_thread_entry(STACK);
                let globals = judged(antt_terms::Globals::on(stack));
                let declared = Declared::default();
                let env = NameEnv {
                    globals: &globals,
                    declared: &declared,
                };
                Scope::new("T", env, Vec::new()).term(&t)
            })
            .unwrap()
            .join()
            .expect("the thread ended normally: no stack overflow")
    })
    .expect_err("too deep for 4 MiB");
    assert_eq!(err.kind, FrontErrorKind::ResourceLimit, "{err}");
    assert!(err.message.contains("resolving the names"), "{err}");
    // and dropping the syntax tree — DEPTH nested boxes — is no recursion either (`Raw`'s Drop)
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || drop(t))
        .unwrap()
        .join()
        .expect("dropped without overflowing the thread");
}

/// The forms the parser builds by LOOPS — application spines, projection chains, `∧`/`∨`
/// chains, the binders of one `λ`/`⟨⟩`, a telescope — are as deep as the text is long, not as
/// it is nested, so no parser probe bounds them and the derived drop, one frame per node,
/// overflowed on a flat application of some twenty million arguments on the 1 GiB thread.
/// `Raw`'s drop frees every subterm off a work list (`ast.rs`): six million such links, stacked,
/// are freed on a 4 MiB thread; and end to end, a flat application of two hundred thousand
/// arguments read on that thread is refused by the probed scope pass and then freed.
#[test]
fn loop_built_syntax_is_freed_without_recursion() {
    use crate::ast::{Raw, Span};
    const STACK: usize = 4 << 20;
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            let sp = Span { start: 0, end: 1 };
            let mut t = Raw::Var("f".into(), 0, sp);
            for _ in 0..1_000_000 {
                t = Raw::App(Box::new(t), Box::new(Raw::Var("x".into(), 0, sp)), sp);
            }
            for _ in 0..1_000_000 {
                t = Raw::Proj(Box::new(t), "p".into(), Vec::new(), sp);
            }
            for _ in 0..1_000_000 {
                t = Raw::CofOr(
                    Box::new(Raw::CofAnd(Box::new(t), Box::new(Raw::CofTop(sp)), sp)),
                    Box::new(Raw::CofBot(sp)),
                    sp,
                );
            }
            // and the binder chains one `λ x₁ … xₙ.`, `⟨i₁ … iₙ⟩` or telescope makes
            for _ in 0..1_000_000 {
                t = Raw::Lam(crate::ast::BinderSort::Term, "y".into(), Box::new(t), sp);
            }
            for _ in 0..1_000_000 {
                t = Raw::PLam("i".into(), Box::new(t), sp);
            }
            for _ in 0..1_000_000 {
                t = Raw::Pi(
                    "y".into(),
                    Box::new(Raw::Var("N".into(), 0, sp)),
                    Box::new(t),
                    sp,
                );
            }
            drop(t);
        })
        .unwrap()
        .join()
        .expect("freed without overflowing the thread");
    let src = format!(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nt : (ℕ → ℕ) → ℕ\nt = λ f. f{}\n",
        " zero".repeat(200_000)
    );
    let err = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let mut s = session(antt_terms::StackBudget::at_thread_entry(STACK));
            s.load(&src).map(|_| ()).map_err(|e| e.kind)
        })
        .unwrap()
        .join()
        .expect("read, refused and freed without overflowing the thread");
    assert!(
        matches!(
            err,
            Err(FrontErrorKind::ResourceLimit | FrontErrorKind::Kernel(_))
        ),
        "{err:?}"
    );
    // the same spine where a DATA declaration meets it before the kernel does: a parameter's
    // type (moved, not copied), the shared declared type of two sorts (stored once), and a
    // constructor's field type, which the signature builder classifies and re-indexes by work
    // lists — each an ordinary error or a located ResourceLimit on the 4 MiB thread, never an
    // overflow
    let spine = " zero".repeat(200_000);
    for src in [
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata D (p : suc{spine}) : Type 0 where\n  c : D p\n"
        ),
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata P | Q : suc{spine} → Type 0 where\n  c : P zero\n"
        ),
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nf : ℕ → ℕ\nf = λ x. x\n\ndata D : Type 0 where\n  c : f{spine} → D\n"
        ),
        // headed by a definition the spine is a kernel `App` chain, which the kernel's signature
        // scan and derivation meet when the declaration is prepared (`vars_below`, `rescope`,
        // `mentions` — work lists now): as a parameter type, an index type, and inside
        // a path constructor's boundary face
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nf : ℕ → ℕ\nf = λ x. x\n\ndata D (p : f{spine}) : Type 0 where\n  c : D p\n"
        ),
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nf : ℕ → ℕ\nf = λ x. x\n\ndata D : f{spine} → Type 0 where\n  c : D zero\n"
        ),
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata B : Type 0 where\n  b : B\n  p : (i : 𝕀) → B [ i = 0 ↦ b | i = 1 ↦ b ]\n\nf : ℕ → B\nf = λ x. b\n\ndata G : Type 0 where\n  g : G\n  h : B → G\n  r : (i : 𝕀) → G [ i = 0 ↦ h (f{spine}) | i = 1 ↦ g ]\n"
        ),
    ] {
        let head: String = src.chars().take(90).collect();
        let r = std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(move || {
                let mut s = session(antt_terms::StackBudget::at_thread_entry(STACK));
                s.load(&src).map(|_| ()).map_err(|e| e.kind)
            })
            .unwrap()
            .join()
            .unwrap_or_else(|_| panic!("overflowed on: {head}…"));
        assert!(r.is_err(), "{head}…: {r:?}");
    }
}

/// The editor front end over the core format (crate::ide): tokens classified by resolution,
/// declaration sites and declared types of top-level names, the first error at its term.
#[test]
fn the_ide_front_end_classifies_resolves_and_reports() {
    use antt_ide::{Analysis, DefSite, TokenKind};
    antt_terms::with_large_stack(|_| {
        // on two helper threads, as the language server analyzes (the answers do not depend on
        // the pool; parallel_oracle.rs holds the whole corpus to that)
        let pool = crate::Pool::new(2);
        let analyze = |src: &str| {
            crate::ide::analyze(src, &pool, antt_terms::StackBudget::UNLIMITED, &opened)
        };
        let src = "-- naturals\ndata ℕ : Type 0 where\n  zero : ℕ\n  suc  : ℕ → ℕ\n\none : ℕ\none = suc zero\n\nbad : ℕ\nbad = suc (one one)\n";
        let a = analyze(src);
        let at = |needle: &str, nth: usize| -> u32 {
            src.match_indices(needle).nth(nth).expect("needle").0 as u32
        };
        let kind_at = |off: u32| {
            a.tokens()
                .into_iter()
                .find(|t| t.span.contains(off))
                .map(|t| t.kind)
        };
        // the comment, the keyword, the sort at its declaration and at a use, a constructor use,
        // a definition use, a numeral
        assert_eq!(kind_at(at("-- naturals", 0)), Some(TokenKind::Comment));
        assert_eq!(kind_at(at("data", 0)), Some(TokenKind::Keyword));
        assert_eq!(kind_at(at("ℕ", 0)), Some(TokenKind::DataType));
        assert_eq!(kind_at(at("ℕ", 2)), Some(TokenKind::DataType)); // in `suc : ℕ → ℕ`
        assert_eq!(kind_at(at("suc zero", 0)), Some(TokenKind::Constructor));
        assert_eq!(kind_at(at("(one one", 0) + 1), Some(TokenKind::Definition)); // `one` in bad's body
        assert_eq!(kind_at(at("0", 0)), Some(TokenKind::Number));
        // a marked name is colored as what it means, the whole token
        let marked = "data ℕ : Type 0 where\n  zero : ℕ\n\none : ℕ\none = zero\n\n\
                      t : (f : ℕ → ℕ → ℕ → ℕ) → (ℕ : ℕ) → (zero one x x : ℕ@1) → ℕ@1\n\
                      t = λ f ℕ zero one x x. f zero@1 one@1 x@1\n";
        let m = analyze(marked);
        for (name, kind) in [
            ("ℕ@1", TokenKind::DataType),
            ("zero@1", TokenKind::Constructor),
            ("one@1", TokenKind::Definition),
            ("x@1", TokenKind::Variable),
        ] {
            let off = marked.rfind(name).expect("needle") as u32;
            let tok = (m.tokens().into_iter()).find(|t| t.span.contains(off));
            let tok = tok.expect("a token");
            assert_eq!(
                (tok.kind, tok.span.end - tok.span.start),
                (kind, name.len() as u32),
                "{name}"
            );
        }
        // go to definition: `zero` in one's body → its constructor line; `one` in bad → its signature
        assert_eq!(
            a.definition(at("suc zero", 0) + 4),
            vec![DefSite::ThisFile(antt_ide::Span::new(
                at("zero", 0) as usize,
                at("zero", 0) as usize + 4
            ))]
        );
        assert_eq!(
            a.definition(at("(one one", 0) + 1),
            vec![DefSite::ThisFile(antt_ide::Span::new(
                at("one", 0) as usize,
                at("one", 0) as usize + 3
            ))]
        );
        // hover: a definition's and a constructor's declared types, also at the declaration itself
        // — a constructor ALWAYS named by its sort, `X.c`, whether or not another sort shares
        // the name: the editor's one key for a constructor (docs/tooling.md; unlike the printer,
        // which qualifies only where the bare name would be ambiguous)
        assert_eq!(a.hover(at("(one one", 0) + 1).unwrap().declared, "one : ℕ");
        assert_eq!(
            a.hover(at("suc zero", 0)).unwrap().declared,
            "ℕ.suc : ℕ → ℕ"
        );
        assert_eq!(a.hover(at("zero", 0)).unwrap().declared, "ℕ.zero : ℕ");
        assert_eq!(a.hover(at("one", 0)).unwrap().declared, "one : ℕ");
        assert!(a.hover(at("-- naturals", 0)).is_none());
        // the error: `one one`, with the kernel's kind
        let d = a.diagnostics();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].kind, "ExpectedFunction");
        // An unused constructor still answers at the end of its name. The colon is out of range.
        let text = "data Bit : Type 0 where\n  zero : Bit\n  one : Bit\n";
        let bits = analyze(text);
        let start = text.find("one").unwrap();
        let site = antt_ide::Span::new(start, start + "one".len());
        assert_eq!(bits.definition(site.start), [DefSite::ThisFile(site)]);
        assert_eq!(bits.hover(site.end).unwrap().declared, "Bit.one : Bit");
        assert!(bits.hover(site.end + 1).is_none());
        assert!(bits.definition(site.end + 1).is_empty());
        // a file that does not even lex still yields the comment and a diagnostic, no panic
        let b = analyze("-- x\n§§§\n");
        assert_eq!(b.diagnostics().len(), 1);
        assert_eq!(b.tokens()[0].kind, TokenKind::Comment);
        // there, too, block comments nest: one comment token, to the outer `-}`
        let nested = "{- {- -} x -}\na\t{- {- -} y -} b\n";
        let spans: Vec<(u32, u32)> = (analyze(nested).tokens().iter())
            .map(|t| (t.span.start, t.span.end))
            .collect();
        let second = nested.rfind("{- {-").unwrap() as u32;
        assert_eq!(spans, [(0, 13), (second, second + 13)]);
        // the clause head refers to its definition; `elim X {…}` colors X itself, not the node
        assert_eq!(kind_at(at("one =", 0)), Some(TokenKind::Definition));
        let csrc = "data U : Type 0 where\n  u : U\nf : U → U\nf = λ x. elim U {0} (λ _. U) u x\n";
        let c = analyze(csrc);
        let u_at = (csrc.find("elim U").unwrap() + 5) as u32;
        let e = c
            .tokens()
            .into_iter()
            .find(|t| t.span.start == u_at)
            .expect("a token at `U` after elim");
        assert_eq!(
            (e.kind, e.span.len()),
            (TokenKind::DataType, 1),
            "{:?}",
            c.tokens()
        );
        // tokens never overlap, whatever the text: half-typed comments, `--` inside names, CRLF
        for src in [
            "a : Type 1\na = Type 0 {-}\nb : Type 1\nb = Type 0\n-- -}\n",
            "a--b : Type 1\na--b = Type 0\nc : Type 1\nc = a--b -- and a comment\n",
            "-- c\r\none : Type 1\r\none = Type 0 {- a\r\nb -}\r\n",
            "{- never closed\nx : Type 0",
            "",
        ] {
            let toks = analyze(src).tokens();
            for w in toks.windows(2) {
                assert!(
                    w[0].span.end <= w[1].span.start,
                    "overlap in {src:?}: {:?} then {:?}",
                    w[0],
                    w[1]
                );
            }
            assert!(toks.iter().all(|t| t.span.end as usize <= src.len()));
        }
    });
}

/// Which files the core front end claims: `.core.antt`, by extension alone (an `-- expect:`
/// header on a plain `.antt` no longer makes it core — fixtures are `.core.antt` themselves).
#[test]
fn the_core_front_end_claims_core_files_only() {
    use antt_ide::FrontEnd;
    let core = crate::ide::CoreText::on(
        crate::Pool::new(0),
        antt_terms::StackBudget::UNLIMITED,
        Box::new(opened),
    );
    assert!(core.handles("/x/Nat.core.antt", "one : Type 1\n"));
    assert!(core.handles(
        "/x/fixtures/accept/core/Church.core.antt",
        "-- expect: accept\n…"
    ));
    assert!(
        !core.handles("/x/List.antt", "module where\n"),
        "plain .antt is the surface language's"
    );
    assert!(!core.handles("/x/notes.txt", "-- expect: accept"));
    assert!(
        !core.handles("/x/Old.antt", "-- expect: accept\n…"),
        "the header no longer decides the file type"
    );
}

/// `offset_of` inverts `line_col` (1-based line, character column), which `antt info` relies on.
#[test]
fn offset_of_inverts_line_col() {
    use crate::lexer::{line_col, offset_of};
    let src = "ab\nλ x. 𝕀y\n\nlast";
    for off in 0..=src.len() {
        if !src.is_char_boundary(off) {
            continue;
        }
        let (l, c) = line_col(src, off);
        assert_eq!(offset_of(src, l, c), Some(off), "offset {off} = {l}:{c}");
    }
    assert_eq!(
        offset_of(src, 2, 99),
        Some(src.find("\n\n").unwrap()),
        "past the end of a line is its end"
    );
    assert_eq!(offset_of(src, 9, 1), None);
    assert_eq!(offset_of(src, 0, 1), None);
}

/// `line_col` answers for EVERY offset: one inside a multi-byte character is that character's
/// position, and one past the end is the end's. (A position comes from a span, and a span can
/// be stale or come from a rewritten cache file; `antt info` positions a definition in another
/// file this way.)
#[test]
fn line_col_is_total() {
    use crate::lexer::{LineMap, line_col};
    let src = "ab\nλ x. 𝕀y\n\nlast";
    let map = LineMap::new(src);
    for off in 0..=src.len() + 3 {
        // the last character boundary at or before the offset, within the text
        let floor = (0..=off.min(src.len()))
            .rev()
            .find(|&o| src.is_char_boundary(o))
            .expect("0 is a boundary");
        assert_eq!(map.line_col(off), map.line_col(floor), "offset {off}");
        assert_eq!(line_col(src, off), map.line_col(floor), "offset {off}");
    }
    // (λ is two bytes at 3..5, 𝕀 four at 9..13: inside either is its start)
    assert_eq!(line_col(src, 4), (2, 1));
    assert_eq!((line_col(src, 10), line_col(src, 12)), ((2, 6), (2, 6)));
    assert_eq!(line_col(src, 13), (2, 7));
    // a text that ends in a multi-byte character (λ at 2..4), and the largest offset there is
    assert_eq!(line_col("a\nλ", 3), (2, 1));
    assert_eq!(line_col(src, usize::MAX), line_col(src, src.len()));
}

/// `LineMap` positions every offset as counting newlines and characters from the start would —
/// including offset 0, line starts, the inside of a multi-byte character's line, a blank line and
/// a text that ends with a newline (whose last, empty line exists).
#[test]
fn line_map_agrees_with_counting() {
    use crate::lexer::LineMap;
    for src in ["ab\nλ x. 𝕀y\n\nlast", "ab\nλ x. 𝕀y\n\nlast\n", "", "\n\n"] {
        let map = LineMap::new(src);
        for off in (0..=src.len()).filter(|&o| src.is_char_boundary(o)) {
            let line = src[..off].matches('\n').count() + 1;
            let col = src[..off]
                .rsplit('\n')
                .next()
                .map_or(0, |l| l.chars().count())
                + 1;
            assert_eq!(map.line_col(off), (line, col), "{src:?} at {off}");
            assert_eq!(map.line(off), line, "{src:?} at {off}");
            assert_eq!(map.offset_of(line, col), Some(off), "{src:?} at {off}");
        }
        assert_eq!(
            map.line(src.len() + 5),
            map.line(src.len()),
            "clamped past the end"
        );
    }
}

/// The kernel's builtins live in `Prim` (`docs/kernel/universe.md`): a binder named `Prim` is
/// renamed apart where the printer writes `Prim.Equiv`, so the printed file reads back; and a
/// file's SORT named like a builtin is what `type_of_name`/`normal_form` answer for the bare
/// name — the builtin only as `Prim.Fiber`.
#[test]
fn builtins_print_by_their_module_and_a_files_own_name_wins_in_queries() {
    let s = load("g : Type 0 → Type 0 → Type 0\ng = λ Prim B. Equiv {0} Prim B\n\ndata Fiber : Type 0 where\n  pt : Fiber\n\nx : Fiber\nx = pt\n").unwrap();
    let reprinted = s.print_all(StackBudget::UNLIMITED).unwrap();
    assert!(
        // (the builtin prints by its full name, QUOTED — `print_all` writes text that loads back
        // whatever the session's names are, and a dotted name is not a plain identifier of the
        // format; the binder is still renamed apart from the name's head segment)
        reprinted.contains("λ Prim' B. \"Prim.Equiv\" {0} Prim' B"),
        "{reprinted}"
    );
    load(&reprinted).unwrap_or_else(|e| panic!("{e}\n{reprinted}"));
    assert_eq!(
        s.type_of_name("Fiber", StackBudget::UNLIMITED)
            .ok()
            .as_deref(),
        Some("Type 0")
    );
    assert!(
        s.normal_form("Fiber", as_it_stands).is_err(),
        "the sort is not a definition"
    );
    assert_eq!(
        s.type_of_name("Prim.Fiber", StackBudget::UNLIMITED)
            .ok()
            .as_deref(),
        Some("(A : Type α) → (B : Type α) → (A → B) → B → Type α")
    );
    assert_eq!(
        s.type_of_name("Equiv", StackBudget::UNLIMITED)
            .ok()
            .as_deref(),
        Some("Type α → Type α → Type α")
    );
}

/// Constructor names shared between sorts in the text format (`docs/kernel/signatures.md`,
/// "Names"; the grammar in `lib.rs`): a bare name denotes the one constructor in view bearing it,
/// `X.c` sort `X`'s always, an ambiguous bare name is `AmbiguousName` naming the spellings, the
/// printer qualifies exactly where needed and what it prints loads back, `print_all` of the
/// declarations reads back too, a local shadows a sort's name (the text is then a projection),
/// and a projection takes no level arguments.
#[test]
fn constructors_are_written_by_their_sort_where_names_are_shared() {
    let base = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\none : ℕ\none = suc zero\n\ndata Bin : Type 0 where\n  zero : Bin\n  twice : Bin → Bin\n\n";
    let s = load(&(base.to_string() + "two : ℕ\ntwo = suc one\n\nb : Bin\nb = twice Bin.zero\n"))
        .unwrap();
    assert_eq!(body(&s, "one"), "suc ℕ.zero");
    assert_eq!(body(&s, "b"), "twice Bin.zero");
    assert_eq!(
        s.type_of_name("ℕ.zero", StackBudget::UNLIMITED)
            .ok()
            .as_deref(),
        Some("ℕ")
    );
    assert_eq!(
        s.type_of_name("Bin.zero", StackBudget::UNLIMITED)
            .ok()
            .as_deref(),
        Some("Bin")
    );
    assert_eq!(
        s.type_of_name("zero", StackBudget::UNLIMITED).ok(),
        None,
        "ambiguous bare name"
    );
    assert_eq!(
        s.type_of_name("twice", StackBudget::UNLIMITED)
            .ok()
            .as_deref(),
        Some("Bin → Bin")
    );
    // what the printer writes — qualified constructors inside the declarations' own types too —
    // is a file that loads again to the same terms
    let reprinted = s.print_all(StackBudget::UNLIMITED).unwrap();
    let again = load(&reprinted).unwrap_or_else(|e| panic!("{e}\n{reprinted}"));
    assert_eq!(body(&again, "one"), "suc ℕ.zero");
    assert_eq!(body(&again, "b"), "twice Bin.zero");
    // a PARAMETER spelled like a sort the printer writes (`ℕ`, once D's own `zero` makes ℕ's
    // print as `ℕ.zero`) is renamed where it is bound too, so the printed declaration reads back
    let s = load("data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nnat : Type 0\nnat = ℕ\n\ndata D (ℕ : Type 0) : (n : nat) → Type 0 where\n  mk : ℕ → D ℕ (suc zero)\n  zero : D ℕ zero\n\nx : D nat (suc ℕ.zero)\nx = mk ℕ.zero\n").unwrap();
    let reprinted = s.print_all(StackBudget::UNLIMITED).unwrap();
    assert!(
        reprinted
            .contains("data D (ℕ' : Type 0) : nat → Type 0 where\n  mk : ℕ' → D ℕ' (suc ℕ.zero)\n"),
        "{reprinted}"
    );
    let again = load(&reprinted).unwrap_or_else(|e| panic!("{e}\n{reprinted}"));
    assert_eq!(body(&again, "x"), "mk ℕ.zero");
    // the bare name, once two sorts bear it
    let (k, msg) = rejection(&(base.to_string() + "x : ℕ\nx = zero\n"));
    assert_eq!(k, FrontErrorKind::AmbiguousName);
    assert!(
        msg.contains("`ℕ.zero`") && msg.contains("`Bin.zero`"),
        "{msg}"
    );
    // the wrong sort's constructor is the kernel's to refuse, by sort not by name
    let (k, _) = rejection(&(base.to_string() + "x : ℕ\nx = Bin.zero\n"));
    assert_eq!(k, FrontErrorKind::Kernel(ErrorKind::ExpectedDataType));
    // a sort that has no such constructor; a definition named like a constructor
    let (k, msg) = rejection(&(base.to_string() + "x : ℕ\nx = ℕ.twice one\n"));
    assert_eq!(k, FrontErrorKind::UnboundName);
    assert!(msg.contains("sort `ℕ` has no constructor `twice`"), "{msg}");
    let (k, msg) = rejection(&(base.to_string() + "zero : Type 1\nzero = Type 0\n"));
    assert_eq!(k, FrontErrorKind::Kernel(ErrorKind::DuplicateDefinition));
    // the holder is named in the kernel's words although it is this file's, not yet installed
    assert!(
        msg.contains("already taken, by a constructor of `ℕ`"),
        "{msg}"
    );
    // one declaration's two constructors of a name: refused, in the kernel's words, before any
    // type is read — also when a later boundary mentions the name (never an ambiguity)
    let (k, msg) = rejection("data D : Type 0 where\n  c : D\n  c : D → D\n");
    assert_eq!(k, FrontErrorKind::Kernel(ErrorKind::DuplicateDefinition));
    assert!(msg.contains("gives the name `c` twice"), "{msg}");
    let (k, _) = rejection(
        "data D : Type 0 where\n  c : D\n  c : D\n  p : (i : 𝕀) → D [i = 0 ↦ c | i = 1 ↦ c]\n",
    );
    assert_eq!(k, FrontErrorKind::Kernel(ErrorKind::DuplicateDefinition));
    // a local `ℕ` shadows the sort: `ℕ.zero` is then a projection from it (and ill-typed here)
    let (k, _) = rejection(&(base.to_string() + "f : ℕ → ℕ\nf = λ ℕ. ℕ.zero\n"));
    assert_eq!(k, FrontErrorKind::Kernel(ErrorKind::ExpectedRecord));
    // level arguments after a real projection are a parse error, after `X.c` a path
    // constructor's (a point constructor refuses them as before)
    let (k, _) = rejection(
        "R : Type 2\nR = {f : Type 1}\nr : R\nr = record {f = Type 0}\nx : Type 1\nx = r.f {0}\n",
    );
    assert_eq!(k, FrontErrorKind::Parse);
    let (k, msg) = rejection(&(base.to_string() + "x : ℕ\nx = ℕ.zero {0}\n"));
    assert_eq!(k, FrontErrorKind::Parse);
    assert!(msg.contains("takes no level arguments"), "{msg}");
    // the editor: `.zero` after `Bin` is the constructor (colored so, and going to its line),
    // `Bin` before it the sort
    antt_terms::with_large_stack(|_| {
        use antt_ide::{Analysis, DefSite, TokenKind};
        let pool = crate::Pool::new(1);
        let src = base.to_string() + "b : Bin\nb = twice Bin.zero\n";
        let a = crate::ide::analyze(&src, &pool, antt_terms::StackBudget::UNLIMITED, &opened);
        let use_at = src.rfind("Bin.zero").unwrap() as u32;
        let tok = |off: u32| {
            a.tokens()
                .into_iter()
                .find(|t| t.span.contains(off))
                .map(|t| t.kind)
        };
        assert_eq!(tok(use_at), Some(TokenKind::DataType));
        assert_eq!(tok(use_at + 4), Some(TokenKind::Constructor)); // inside `.zero`
        let decl = src.find("zero : Bin").unwrap();
        assert_eq!(
            a.definition(use_at + 5),
            vec![DefSite::ThisFile(antt_ide::Span::new(decl, decl + 4))]
        );
        assert_eq!(a.hover(use_at + 5).unwrap().declared, "Bin.zero : Bin");
    });
}

/// Quoted names (`crate::names::text_name`): a name between double quotes is ONE
/// identifier whatever delimiters or keyword it holds, and `x."f"` a projection — how a surface
/// module's qualified and operator names travel through this format (antt-elab's checked-module
/// artifacts). And a name whose last UTF-8 byte is 0x85 (`𝔅`) followed by `.f` is a projection:
/// the lexer once read the byte as the NEL space and split it.
#[test]
fn quoted_names_and_projections_after_multibyte_names_lex_as_one_token_each() {
    use crate::lexer::{Tok, lex};
    let src = "\"Core.Path.◌≡◌\" {ℓ} A (r.\"the\") 𝔅.pure";
    let toks: Vec<Tok> = lex(src, 0, src.len())
        .unwrap()
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        matches!(&toks[0], Tok::Ident(n) if n == "Core.Path.◌≡◌"),
        "{toks:?}"
    );
    assert!(
        toks.iter().any(|t| matches!(t, Tok::Proj(f) if f == "the")),
        "{toks:?}"
    );
    assert!(
        toks.iter()
            .any(|t| matches!(t, Tok::Proj(f) if f == "pure")),
        "{toks:?}"
    );
    assert!(!toks.contains(&Tok::Dot), "{toks:?}");
    assert!(lex("\"unclosed", 0, 9).is_err());
    // a definition so named loads and prints back quoted
    let s = load("\"M.id\" {ℓ} : (A : Type ℓ) → A → A\n\"M.id\" = λ A a. a\n\n\"M.use\" : (A : Type 0) → A → A\n\"M.use\" = λ A a. \"M.id\" {0} A a\n").unwrap();
    let text = s.print_all(StackBudget::UNLIMITED).unwrap();
    assert!(
        text.contains("\"M.use\" = λ A a. \"M.id\" {0} A a"),
        "{text}"
    );
    assert_eq!(
        load(&text)
            .unwrap()
            .print_all(StackBudget::UNLIMITED)
            .unwrap(),
        text
    );
}

/// An `Ext` type's boundary inside a `let`'s TYPE: its `[` re-admits equations as
/// cofibrations (the let's type otherwise refuses `=` until its own), as every other system's
/// bracket does — the elaborator writes such lets in its checked-module artifacts.
#[test]
fn an_ext_boundary_inside_a_let_type_reads_its_equations() {
    let s = load(
        "f : (A : Type 0) → (a : A) → Ext (i. A) [i = 0 ↦ a | 1 = i ↦ a]\nf = λ A a. let p : Ext (i. A) [i = 0 ↦ a | 1 = i ↦ a] = ⟨i⟩ a in p\n",
    );
    let s = s.unwrap_or_else(|e| panic!("{}", e.message));
    assert_eq!(
        load(&s.print_all(StackBudget::UNLIMITED).unwrap())
            .unwrap()
            .print_all(StackBudget::UNLIMITED)
            .unwrap(),
        s.print_all(StackBudget::UNLIMITED).unwrap()
    );
}

/// A name as the printers write it is read back as that one name, whatever stands before and after
/// it. (`{-a}` once opened a block comment and `{b-}` closed it, so that the reference checker never
/// read the items between two such level lists of a listing, and said yes to the rest.)
#[test]
fn a_written_name_reads_back_as_itself_wherever_it_stands() {
    use crate::names::{is_text_name, text_label, text_name};
    let lex = |text: &str| -> Vec<String> {
        let toks = crate::lexer::lex(text, 0, text.len()).unwrap_or_else(|e| panic!("{text}: {e}"));
        toks.into_iter().map(|(t, _)| format!("{t:?}")).collect()
    };
    let names = [
        "-",
        "-a",
        "b-",
        "-a-",
        "--",
        "--x",
        "-}",
        "{-",
        "-1",
        "1-",
        "a--b",
        "a-b",
        "is-prop",
        "‹…›",
        "x'",
        "_",
        "*",
        "+",
        "let",
        "Type",
        "a b",
        "?",
        "?x",
        "x?",
        "a@1",
        "λ",
        "→",
        "i0",
        "α",
        "·",
        "≡-refl",
        "{",
        "}",
        "01",
        "007",
        "12345678901",
    ];
    let (before, after) = (
        ["", "{", "(", "[", "x ", "{x ", ": "],
        ["", "}", ")", "]", " x", " x}", " :", " @ 0"],
    );
    for name in names {
        // (with its mark it is one token)
        let marked = format!("{}@1", text_name(name));
        assert_eq!(lex(&marked), [format!("Marked({name:?}, 1)")], "{marked}");
        for written in [text_name(name), text_label(name)] {
            for (b, a) in before
                .iter()
                .flat_map(|b| after.iter().map(move |a| (b, a)))
            {
                let (text, alone) = (format!("{b}{written}{a}"), format!("\"{name}\""));
                assert_eq!(lex(&text), [lex(b), lex(&alone), lex(a)].concat(), "{text}");
            }
        }
    }
    // a number as one writes it stands bare as a field's name, and nowhere else; there it is one token
    for number in ["0", "7", "12", "123456789"] {
        assert!(!is_text_name(number), "{number}");
        assert_eq!(text_label(number), number);
        for text in [
            format!("{{{number} : A}}"),
            format!("x.{number}"),
            format!("{{{number} = x}}"),
        ] {
            let quoted = text.replace(number, &format!("\"{number}\""));
            assert_eq!(lex(&text).len(), lex(&quoted).len(), "{text}");
        }
    }
    for number in ["00", "01", "1234567890", "9999999999"] {
        assert_eq!(text_label(number), format!("\"{number}\""));
    }
}

/// Every string is a name, and its quoted spelling reads back as it: each Unicode scalar value alone,
/// and between two letters.
#[test]
fn every_character_has_a_spelling_in_a_quoted_name() {
    use crate::lexer::{Tok, lex};
    use crate::names::{is_escaped, pieces, text_name};
    for c in (0..=0x10ffff).filter_map(char::from_u32) {
        for name in [c.to_string(), format!("a{c}b")] {
            let quoted = format!("\"{}\"", pieces(&name));
            assert_eq!(quoted.contains('\\'), is_escaped(c), "{quoted}");
            // (its quoted spelling, and what the printers write, which may be the bare word)
            for text in [&*quoted, &*text_name(&name)] {
                let toks = lex(text, 0, text.len()).unwrap_or_else(|e| panic!("{text}: {e}"));
                assert!(
                    matches!(&toks[..], [(Tok::Ident(n), _)] if *n == name),
                    "{text}: {toks:?}"
                );
            }
        }
    }
}

/// A name has one quoted spelling: whatever else a backslash does is a lexical error, and so is a backslash
/// outside quotes that begins no native literal.
#[test]
fn an_escape_is_written_in_one_way_and_only_where_it_is_needed() {
    use crate::lexer::{Tok, lex};
    let read = |text: &str| lex(text, 0, text.len());
    for (text, name) in [
        ("\"\"", ""),
        ("\"\\u{a}\"", "\n"),
        ("\"\\u{0}\"", "\0"),
        ("\"\\u{22}\\u{5c}\"", "\"\\"),
        ("\"a\\u{200b}\"", "a\u{200b}"),
        ("\" \"", " "),
    ] {
        let toks = read(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert!(
            matches!(&toks[..], [(Tok::Ident(n), _)] if n == name),
            "{text}: {toks:?}"
        );
    }
    let toks = read("x.\"\\u{22}\" \"\".\"\" \"\"@1").unwrap();
    let shown: Vec<String> = toks.iter().map(|(t, _)| format!("{t:?}")).collect();
    assert_eq!(
        shown,
        [
            "Ident(\"x\")",
            "Proj(\"\\\"\")",
            "Ident(\"\")",
            "Proj(\"\")",
            "Marked(\"\", 1)"
        ],
    );
    for text in [
        "\"\\u{00}\"",
        "\"\\u{0a}\"",
        "\"\\u{A}\"",
        "\"\\u{}\"",
        "\"\\u{12\"",
        "\"\\u{1234567}\"",
        "\"\\u{d800}\"",
        "\"\\u{110000}\"",
        "\"\\u{20}\"",
        "\"\\u{61}\"",
        "\"\\n\"",
        "\"\\\\\"",
        "\"a\\\"",
        "\"\\",
        "\"a",
        "\"a\nb\"",
        "a\\b",
        "\\",
        "x.a\\b",
        "x.\\",
    ] {
        let e = read(text).err().unwrap_or_else(|| panic!("{text} is read"));
        assert_eq!(e.kind, FrontErrorKind::Parse, "{text}: {e}");
    }
    // an error points at the backslash, also after an earlier escape and a character of several bytes
    let e = read("x \"é\\u{a}\\u{61}\"").expect_err("not needed");
    assert_eq!(e.span.map(|s| s.0), Some("x \"é\\u{a}".len()), "{e}");
    let e = read("\"a\n  b\"").expect_err("not closed");
    assert!(
        e.message
            .contains("a quoted name must end on the line it starts on"),
        "{e}"
    );
}

/// The empty name is a name like any other: a definition's, a binder's, a label's, a field's, a level's. No
/// binder that cannot be named answers to it, or to any other spelling: not the hidden dimension under
/// which a path's type stands, nor the earlier names of `(x y : A) →`.
#[test]
fn the_empty_name_is_a_name() {
    let s = load(
        "\"\" : Type 1\n\"\" = Type 0\n\n\
         two : Type 1\ntwo = (x y : \"\") → \"\"\n\n\
         id : (A : Type 0) → A → A\nid = λ A \"\". \"\"\n\n\
         refl : (A : Type 0) (\"\" : A) → Path A \"\" \"\"\nrefl = λ A \"\". ⟨i⟩ \"\"\n\n\
         R : Type 1\nR = {\"\" : Type 0; z : \"\"}\n\n\
         w : (r : R) → r.\"\"\nw = λ r. r.z\n\n\
         l {\"\"} : Type (\"\" + 1)\nl = Type \"\"\n\n\
         record Q : Type 1 where\n  \"\" : Type 0\n  z : \"\"\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(s.globals().lookup("").is_some());
    // (were y's domain read under x by that name, it would be no type)
    load("data \"\" : Type 0 where\n  c : \"\"\n\ntwo : Type 0\ntwo = (x y : \"\") → \"\"\n")
        .unwrap_or_else(|e| panic!("{e}"));
    // (the proof that `λ [φ].` binds can be named: as a variable it is spelled `"*"`. The reader takes
    // it for that variable, so the refusal is the kernel's: a proof variable may stand nowhere)
    let e = load("t : [⊤] → Type 1\nt = λ [⊤]. \"*\"\n")
        .err()
        .expect("a proof variable is no term");
    assert_eq!(e.kind, FrontErrorKind::Kernel(ErrorKind::IllSorted), "{e}");
    assert!(e.to_string().contains("a proof variable"), "{e}");
    // with nothing of the name in scope it is unbound, wherever it stands in a path type
    for path in [
        "Path A \"\" \"\"",
        "Path \"\" A A",
        "Path \"_\" A A",
        "PathP (i. \"\") A A",
    ] {
        let e = load(&format!("p : (A : Type 0) → Type 1\np = λ A. {path}\n")).err();
        assert_eq!(
            e.map(|e| e.kind),
            Some(FrontErrorKind::UnboundName),
            "{path}"
        );
    }
}

/// A declared record's field hides a constructor, which is printed with a mark.
#[test]
fn a_constructor_behind_a_field_is_printed_with_a_mark() {
    let s = load("data D : Type 0 where\n  c : D\n\ndata E : D → Type 0 where\n  e : E c\n\nrecord Rc : Type 0 where\n  c : D\n  z : E D.c\n").unwrap();
    let text = s.print_all(StackBudget::UNLIMITED).unwrap();
    assert!(text.contains("  c : D\n  z : E c@1\n"), "{text}");
    let again = load(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
    assert_same_items(&s, &again, &text);
}

/// What `x@k` means: the binding of the spelling `x` after `k` nearer ones: the locals, innermost first; then
/// the top-level item of the name; then the built-in. Each text is well typed only under that reading.
#[test]
fn a_mark_passes_over_so_many_bindings() {
    let before = "data N : Type 0 where\n  zero : N\n\ndata B : Type 0 where\n  tt : B\n\n\
                  data IsN : N → Type 0 where\n  isn : IsN zero\n\n\
                  x : N\nx = zero\n\n";
    for (text, kind) in [
        ("t : (x : B) → (x : N) → IsN x → B\nt = λ x x p. x@1", None),
        ("t : (x : B) → (x : N) → IsN x → N\nt = λ x x p. x@2", None),
        ("t : (x : B) → (x : B) → IsN x@2\nt = λ x x. isn", None),
        ("t : (x : B) → IsN x@1\nt = λ x. isn", None),
        // a label, a field of a declared record, a let, a dimension
        ("t : Type 0\nt = {x : B; p : IsN x@1}", None),
        ("record R : Type 0 where\n  x : B\n  p : IsN x@1", None),
        ("t : IsN x\nt = let x : B = tt in the (IsN x@1) isn", None),
        // a sort and a constructor past a local; a constructor with its fields; by its sort
        ("t : (N : B) → N@1\nt = λ N. zero", None),
        ("t : (zero : B) → IsN zero@1\nt = λ zero. isn", None),
        ("t : (N : B) → IsN N@1.zero\nt = λ N. isn", None),
        // a projection from what the marked name means
        ("t : (r : {f : N}) → (r : B) → N\nt = λ r r. r@1.f", None),
        // the built-in past a definition of its name, and with level arguments
        (
            "Equiv : N\nEquiv = zero\n\nt : Type 0\nt = Equiv@1 {0} N N",
            None,
        ),
        (
            "t : (Equiv : B) → Type 0\nt = λ Equiv. Equiv@1 {0} N N",
            None,
        ),
        // an own sort, with the declaration's level parameters
        (
            "data D {a} (D : N) : Type a where\n  c : IsN D → D@1 {a} D",
            None,
        ),
        // the built-in stands past an ITEM of its name, and past nothing else; `Prim@k` is never the module;
        // past the item stands no sort; nor a constructor to be applied
        (
            "t : Type 0\nt = Equiv@1 {0} N N",
            Some(FrontErrorKind::UnboundName),
        ),
        (
            "t : (Equiv : B) → Type 0\nt = λ Equiv. Equiv@2 {0} N N",
            Some(FrontErrorKind::UnboundName),
        ),
        (
            "t : Type 0\nt = Prim@1.Equiv",
            Some(FrontErrorKind::UnboundName),
        ),
        ("t : N\nt = N@1.zero", Some(FrontErrorKind::UnboundName)),
        (
            "t : (N : B) → N@1\nt = λ N. N@2.zero",
            Some(FrontErrorKind::UnboundName),
        ),
        ("t : N\nt = zero@1 zero", Some(FrontErrorKind::UnboundName)),
        // more than there are; the wrong one
        (
            "t : (x : B) → N\nt = λ x. x@2",
            Some(FrontErrorKind::UnboundName),
        ),
        ("t : N\nt = zero@1", Some(FrontErrorKind::UnboundName)),
        (
            "t : (x : B) → (x : N) → N\nt = λ x x. x@1",
            Some(FrontErrorKind::Kernel(antt_terms::ErrorKind::TypeMismatch)),
        ),
        // where no marked name may stand
        ("t : (x@1 : B) → B\nt = λ x. x", Some(FrontErrorKind::Parse)),
        ("t : B → B\nt = λ x@1. tt", Some(FrontErrorKind::Parse)),
        ("t@1 : B\nt = tt", Some(FrontErrorKind::Parse)),
        ("t : Type 0\nt = {x@1 : B}", Some(FrontErrorKind::Parse)),
        (
            "t {a} : Type (a@1 + 1)\nt = Type a",
            Some(FrontErrorKind::Parse),
        ),
        (
            "t : (N : B) → N@1 → B\nt = λ N. elim N@1 {0} (λ n. B) tt",
            Some(FrontErrorKind::Parse),
        ),
        // what ends the digits; a digit that is none of the ten is a name's character
        (
            "t : (f : B → N) → (f : B) → (y : B) → N\nt = λ f f y. f@1(y)",
            None,
        ),
        (
            "t : (f : B → N) → (f : B) → (\"y\" : B) → N\nt = λ f f y. f@1\"y\"",
            None,
        ),
        ("t : (𝟏 : N) → (𝟏 : B) → N\nt = λ 𝟏 𝟏. 𝟏@1", None),
        (
            "t : (x : N) → (x : B) → N\nt = λ x x. x@1-- note",
            Some(FrontErrorKind::Parse),
        ),
        // what the printer writes for a label `_` that is meant (the kernel's API alone makes one) is refused,
        // also where a top-level item is named `_`
        (
            "data _ : Type 0 where\n\nt : Type 1\nt = {_ : Type 0; z : _@0}",
            Some(FrontErrorKind::Parse),
        ),
        (
            "data _ : Type 0 where\n\nt : Type 1\nt = {_ : Type 0; z : _}",
            None,
        ),
        // `_` has at most one binding
        ("t : B → B\nt = λ _. _@1", Some(FrontErrorKind::UnboundName)),
        // a mark is written in one way
        ("t : (x : B) → B\nt = λ x. x@0", Some(FrontErrorKind::Parse)),
        (
            "t : (x : B) → N\nt = λ x. x@01",
            Some(FrontErrorKind::Parse),
        ),
        (
            "t : (x : B) → N\nt = λ x. x@1x",
            Some(FrontErrorKind::Parse),
        ),
        (
            "t : (x : B) → N\nt = λ x. x@4294967296",
            Some(FrontErrorKind::Parse),
        ),
    ] {
        let got = load(&format!("{before}{text}\n")).err().map(|e| e.kind);
        assert_eq!(got, kind, "{text}");
    }
}

/// A label `_`, and a declared record's field `_`, that a later field means: the kernel's API alone makes them. A label binds whatever its spelling, so each is printed
/// `_`, and the print reads back as the same item, also beside a top-level item named `_` (it was printed `_@0`, which
/// is refused).
#[test]
fn an_underscore_that_is_meant_is_printed_as_text_that_reads_back() {
    use antt_terms::syntax::{Ix, Tm};
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty1, body, sig) = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        let meant = || ts.add(Tm::Var(Ix(0)));
        let fields = ts.fields(&[(ts.name("_"), level(0)), (ts.name("z"), meant())]);
        let sig = antt_terms::record::RecordSig {
            name: "R".into(),
            level_names: vec![],
            level: antt_terms::level::Level::constant(1),
            params: vec![],
            fields: vec![("_".into(), level(0)), ("z".into(), meant())],
        };
        (level(1), ts.add(Tm::RecTy(fields)), sig)
    };
    let t = g.add_definition("t", &[], ty1, body).expect("t checks");
    let r = g.add_record(&sig).expect("R checks");
    let printed = [
        crate::session::print_def(&g, t, StackBudget::UNLIMITED)
            .unwrap()
            .expect("a definition"),
        crate::session::print_record(&g, r, StackBudget::UNLIMITED)
            .unwrap()
            .expect("a record"),
    ];
    assert!(
        printed[0].contains("t = {_ : Type 0; z : _}"),
        "{}",
        printed[0]
    );
    assert!(
        printed[1].contains("  _ : Type 0\n  z : _\n"),
        "{}",
        printed[1]
    );
    let built = (g.body_hash(t), g.record_hash(r));
    for before in [
        "",
        "data _ : Type 0 where\n\n",
        "record _ : Type 0 where\n\n",
    ] {
        let text = format!("{before}{}\n{}", printed[0], printed[1]);
        let s = load(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let read = s.globals();
        let t = read.lookup("t").expect("t");
        let r = (s.items().iter().rev())
            .find_map(|item| match item {
                crate::Item::Record(r) => Some(*r),
                _ => None,
            })
            .expect("R");
        assert_eq!((read.body_hash(t), read.record_hash(r)), built, "{text}");
    }
    // `_@0` is still no mark
    let e = load("t : Type 1\nt = {_ : Type 0; z : _@0}\n")
        .err()
        .expect("refused");
    assert_eq!(e.kind, FrontErrorKind::Parse);
    assert!(
        e.message.contains("after `@` a mark has a number from 1"),
        "{e}"
    );
}

/// What is said of a mark that means nothing, and of a constructor whose sort a local hides.
#[test]
fn messages_about_marks_state_the_mark() {
    let before = "data D1 : Type 0 where\n  c : D1\n\ndata D2 : Type 0 where\n  c : D2\n\n";
    let said = |text: &str| {
        load(&format!("{before}{text}\n"))
            .err()
            .expect(text)
            .message
    };
    let unbound = said("t : (x : D1) → D1\nt = λ x. x@2");
    assert!(
        unbound.contains("`x@2` is not in scope: the mark passes over more bindings of `x`"),
        "{unbound}"
    );
    let ambiguous = said("t : (D1 : D2) → (D1 : D2) → D2\nt = λ D1 D1. c");
    assert!(
        ambiguous.contains("write it by its sort: `D1@2.c` or `D2.c`"),
        "{ambiguous}"
    );
    load(&format!(
        "{before}t : (D1 : D2) → (D1 : D2) → D1@2\nt = λ D1 D1. D1@2.c\n"
    ))
    .unwrap();
    // a head is stated with its mark: bare, it would be another thing at that place
    let e = "data E : Type 0 where\n  e : D1 → E\n\n";
    for (text, states) in [
        (
            "t : (D1 : D2) → D2\nt = λ D1. D1@1.nope",
            "`D1@1.nope`: sort `D1@1` has no constructor `nope`",
        ),
        (
            "t : (x x : D1) → D1\nt = λ x x. x@1 {0}",
            "`x@1` is a local variable",
        ),
        (
            "t : (e : D1) → E\nt = λ e. e@1",
            "the constructor `e@1` must be applied",
        ),
        (
            "t : (e : D1) → E\nt = λ e. e@1 e e",
            "the constructor `e@1` must be applied",
        ),
        (
            "t : (E : D1) → E@1\nt = λ E. E@1.e",
            "the constructor `E@1.e` must be applied",
        ),
        (
            "t : (E : D1) → E@1\nt = λ E. E@1.e E E",
            "the constructor `E@1.e` must be applied",
        ),
    ] {
        let message = said(&format!("{e}{text}"));
        assert!(message.contains(states), "{text}: {message}");
    }
    // where a marked name stands for a binder, a label, a level or the sort after `elim`, the parser says
    // what the token is and where one may stand (not everywhere: of a declaration's parameters
    // `(y x@1 : A)` it sees the first name only)
    for text in [
        "t : D1 → D1\nt = λ x@1. c",
        "t : (x@1 : D1) → D1\nt = λ x. x",
        "t : (x@1 y z : D1) → D1\nt = λ x y z. x",
        "t : (x y@1 z : D1) → D1\nt = λ x y z. x",
        "t : 𝕀 → D1\nt = λ (i@1 : 𝕀). D1.c",
        "t : Type 0\nt = {x@1 : D1}",
        "t : D1 → D1\nt = elim D1@1 {0} (λ x. D1) D1.c",
        "record R@1 : Type 0 where",
        "data D (x@1 : D1) : Type 0 where",
    ] {
        let message = said(text);
        let told = message.matches("marked name").count() == 1
            && message.contains("@1`")
            && message.contains(" stands where a name is used as a term, not where one is bound");
        assert!(told, "{text}: {message}");
    }
    // no marked name near the fault, or an honest one further off: no hint
    for text in [
        "t : D1\nt = λ. c",
        "t : (x x : D1) → D1\nt = λ x x. f (x@1) )",
        "t : (x x : D1) → Type 0\nt = λ x x. {a : f x@1 b : D1}",
    ] {
        assert!(!said(text).contains("marked name"), "{text}");
    }
}

/// Everywhere else `@` is the extension application's, as it was.
#[test]
fn an_at_sign_that_is_no_mark_applies_an_extension() {
    let before = "data N : Type 0 where\n  zero : N\n\n";
    for at in [
        "p @ 1",
        "p @1",
        "p@ 1",
        "p@i",
        "(p)@1",
        "p{- -}@1",
        "r.f@1",
        "r.\"f\"@1",
        "p@𝟏",
        "p@₁",
        "p@1@1",
    ] {
        let text = format!(
            "{before}t : (p p : Path N zero zero) → (r : {{f : Path N zero zero}}) → (i 𝟏 ₁ : 𝕀) → N\n\
             t = λ p p r (i 𝟏 ₁ : 𝕀). {at}\n"
        );
        load(&text).unwrap_or_else(|e| panic!("{at}: {e}"));
    }
}

/// A message is one line, whatever the names it states hold.
#[test]
fn a_name_with_a_line_end_does_not_break_a_message() {
    let e = load("x : Type 1\nx = \"a\\u{a}ok (1 definition)\"\n")
        .err()
        .expect("unbound");
    let said = e.to_string();
    assert!(
        said.contains("`a\\u{a}ok (1 definition)` is not in scope") && !said.contains('\n'),
        "{said}"
    );
    // the prose of a message is left as it is written
    let e = load("x : Type 1\nx = \"\\n\"\n").err().expect("no escape");
    assert!(e.to_string().contains("an escape is `\\u{H}`"), "{e}");
    let e = load("a\\b : Type 1\n").err().expect("a backslash");
    assert!(e.to_string().contains("`\"a\\u{22}b\"`"), "{e}");
    // the editor's diagnostic and its hover are one line each too
    use antt_ide::Analysis;
    let text = "\"a\\u{a}b\" : Type 1\n\"a\\u{a}b\" = Type 0\n\nx : Type 1\nx = \"c\\u{a}d\"\n";
    let a = antt_terms::with_large_stack(move |stack| {
        let arena = antt_terms::syntax::ArenaCapacity::SMALL;
        crate::ide::analyze_in(text, &crate::Pool::new(0), stack, arena, &opened)
    });
    assert!(a.diagnostics().iter().all(|d| !d.message.contains('\n')));
    assert!(
        a.diagnostics()
            .iter()
            .any(|d| d.message.contains("`c\\u{a}d`"))
    );
    let hover = (0..9).find_map(|at| a.hover(at)).expect("a hover");
    assert_eq!(hover.declared, "a\\u{a}b : Type 1");
}

/// Texts whose names were made to hide something from whoever reads the listing. Outside quoted names a
/// listing of them has nothing that opens or closes a comment but `--` at the start of a line, and each
/// item's header stands at the start of a line, in order. And the core text reads back as the same items.
#[test]
fn a_listing_hides_nothing_behind_a_name() {
    let texts = [
        // level lists that once opened and closed a comment around `hidden`
        "data X { -a } : Type 0 where\n\nhidden : Type 1\nhidden = Type 0\n\ndata Y { b- } : Type 0 where\n",
        "record R { -a } : Type 0 where\n\nhidden : Type 1\nhidden = Type 0\n\nrecord S { b- } : Type 0 where\n",
        // a level list that was a whole comment
        "record R { -a- } : Type 0 where\n",
        // the comment closed from inside a quoted binder, which went on to state another type
        "f {\"-a\"} : let \"-} : (Type 7) -- \" : Type 1 = Type 0 in Type 1\nf = Type 0\n",
        // an item that lost its own level list
        "f {\"-a\" \"b-\"} : Type 1\nf = Type 0\n\ng : Type 1\ng = f {0, 0}\n",
        // a level parameter spelled like a level
        "f {\"0\"} : Type (\"0\" + 1)\nf = Type \"0\"\n\ng : Type 2\ng = f {1}\n",
        // labels that are one number and two names
        "R : Type 1\nR = {\"1\" : Type 0; \"01\" : Type 0; z : \"1\"}\n",
        // a binder spelled like the printer's mark
        "f : (A : Type 0) → A → A\nf = λ A \"‹…›\". \"‹…›\"\n",
        // names that only an escape can spell: a level that once closed its quotes and stated another
        // type, with a comment or a line end after it; the empty name; what no text may hold
        "f {\"a\\u{22}} : (Pi _ (Type 1) (Type 1)) --\"} : (b : Type 0) → Type 1\nf = λ b. Type 0\n",
        "f {\"a\\u{22}} : (Pi _ (Type 1) (Type 1))\\u{a}-- \"} : (b : Type 0) → Type 1\nf = λ b. Type 0\n",
        "\"\" : Type 1\n\"\" = Type 0\n\ng : (\"\\u{5c}\" : \"\") → \"\"\ng = λ \"\\u{0}\". \"\\u{0}\"\n",
        "R : Type 1\nR = {\"\" : Type 0; \"\\u{200b}\" : \"\"; \"\\u{a}\" : \"\"}\n\nw : (r : R) → r.\"\"\nw = λ r. r.\"\\u{a}\"\n",
        "data \"\\u{22}\" : Type 0 where\n  \"\" : \"\\u{22}\"\n  \"\\u{a}\" : \"\\u{22}\" → \"\\u{22}\"\n",
    ];
    for src in texts {
        let s = load(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        let listing = print_listing(&encode_session(&s)).expect("a listing");
        for line in listing.lines().filter(|l| !l.starts_with("--")) {
            // (every second piece between double quotes is a quoted name)
            for bare in line.split('"').step_by(2) {
                assert!(
                    !["{-", "-}", "--"].iter().any(|c| bare.contains(c)),
                    "{line}"
                );
            }
        }
        let g = s.globals();
        let mut rest = listing.as_str();
        for it in s.items() {
            let header = match *it {
                crate::Item::Def(d) => {
                    format!("\n{} ", crate::names::text_name(&g.def(d).unwrap().name))
                }
                crate::Item::Data(_) => "\ndata ".to_string(),
                crate::Item::Record(r) => {
                    format!(
                        "\nrecord {} ",
                        crate::names::text_name(&g.record(r).unwrap().name)
                    )
                }
            };
            let text = format!("\n{rest}");
            let at = text
                .find(&header)
                .unwrap_or_else(|| panic!("{header:?} in {listing}"));
            rest = &rest[at + header.len() - 1..];
        }
        let text = s.print_all(StackBudget::UNLIMITED).unwrap();
        let again = load(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_same_items(&s, &again, &text);
    }
    let listed = |src: &str| print_listing(&encode_session(&load(src).unwrap())).unwrap();
    let levels = listed("f {\"0\"} : Type (\"0\" + 1)\nf = Type \"0\"\n");
    assert!(
        levels.contains("f {\"0\"} : (Type \"0\" + 1)\nf = (Type \"0\")"),
        "{levels}"
    );
    let labels = listed("R : Type 1\nR = {\"1\" : Type 0; \"01\" : Type 0; z : \"1\"}\n");
    assert!(
        labels.contains("(Sg (1 (Type 0)) (\"01\" (Type 0)) (z 1))"),
        "{labels}"
    );
}

/// A declared record's field is written, and meant by the later fields, under the name it has, whatever
/// that is: a numeral or the empty name (for which the printer of terms would invent `x`), the name of a
/// global that an earlier field means, of the record's own level parameter, or of the proof of a
/// `λ [φ].` in another field (from all of which it would prime a binder of its own). A binder inside a
/// parameter's type keeps a name that only a field has. A parameter's name can be changed, and where it is,
/// the new one keeps off the fields' too.
#[test]
fn a_declared_records_fields_are_printed_under_their_own_names() {
    let before = "x : Type 1\nx = Type 0\n\na : Type 1\na = Type 0\n\na' : Type 1\na' = Type 0\n\n\
                  \"*'\" : Type 1\n\"*'\" = Type 0\n\nP : ([⊤] → Type 0) → Type 0\nP = λ u. u *\n\n";
    for (record, printed) in [
        (
            "record Q : Type 1 where\n  \"7\" : Type 0\n  z : \"7\"\n",
            "  \"7\" : Type 0\n  z : \"7\"\n",
        ),
        (
            "record Q : Type 1 where\n  \"01\" : Type 0\n  z : \"01\"\n",
            "  z : \"01\"\n",
        ),
        (
            "record Q : Type 1 where\n  x : Type 0\n  \"\" : Type 0\n  z : \"\"\n",
            "  z : \"\"\n",
        ),
        (
            "record Q : Type 1 where\n  b : a\n  a : Type 0\n  c : a\n",
            "  b : a\n  a : Type 0\n  c : a\n",
        ),
        (
            "record Q {a} : Type (a + 1) where\n  a : Type a\n  c : a\n",
            "  a : Type a\n  c : a\n",
        ),
        (
            "record Q : Type 1 where\n  \"*\" : Type 0\n  y : Type 0\n  g : P (λ [⊤]. y)\n  h : \"*\"\n",
            "  h : \"*\"\n",
        ),
        (
            "record Q (\"7\" : Type 0) : Type 1 where\n  x : \"7\"\n",
            "record Q (\"7\" : Type 0) : Type 1 where\n  x : \"7\"\n",
        ),
        (
            "record Q (C : (a : Type 0) → a → Type 0) : Type 1 where\n  a : Type 0\n",
            "record Q (C : (a : Type 0) → a → Type 0)",
        ),
    ] {
        let s = load(&format!("{before}{record}")).unwrap_or_else(|e| panic!("{record}: {e}"));
        let text = s.print_all(StackBudget::UNLIMITED).unwrap();
        assert!(text.contains(printed), "{text}");
        let again = load(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_same_items(&s, &again, &text);
    }
}

/// The printers decide by the lexer's own tables what stands bare: a word of the format is quoted, an
/// ordinary name is not.
#[test]
fn a_word_of_the_format_is_quoted_and_an_ordinary_name_is_not() {
    use crate::names::{is_text_name, text_name};
    for word in [
        "let",
        "in",
        "the",
        "Type",
        "record",
        "+",
        "data",
        "where",
        "elim",
        "com",
        "𝕀",
        "𝔽",
        "*",
        "Ext",
        "PathP",
        "Path",
        "coe",
        "fcoe",
        "tcoe",
        "hcom",
        "V",
        "vin",
        "vproj",
        "box",
        "cap",
        "in_s",
        "out_s",
        "Sub",
        "Core.Path.refl",
        "◌×◌",
        "is-prop?no",
        "0",
    ] {
        assert_eq!(text_name(word), format!("\"{word}\""));
    }
    for plain in ["x", "x'", "Nat·add", "◌⊕◌", "ℓ₁", "lets", "Types"] {
        assert!(is_text_name(plain) && text_name(plain) == plain, "{plain}");
    }
}

// ============================================================ characters no text may hold
// (lexer.rs `is_forbidden`; the table is generated: tools/invisible-characters)

/// What the lookup's binary search and its ASCII short cut rely on: the ranges are in order, do
/// not overlap, hold only code points a `char` can be, and start above ASCII. Two ranges of one
/// class never touch (the generator merges them), so the table has one spelling.
#[test]
fn the_invisible_table_is_sorted_disjoint_and_merged() {
    use crate::invisible_table::INVISIBLE;
    assert!(INVISIBLE[0].0 > 0x7F);
    for &(first, last, _) in INVISIBLE {
        assert!(first <= last, "U+{first:04X}..U+{last:04X}");
        assert!(char::from_u32(first).is_some() && char::from_u32(last).is_some());
        assert!(
            last < 0xD800 || first > 0xDFFF,
            "U+{first:04X}..U+{last:04X} runs over the surrogates"
        );
    }
    for w in INVISIBLE.windows(2) {
        assert!(w[0].1 < w[1].0, "out of order at U+{:04X}", w[1].0);
        assert!(
            w[0].1 + 1 < w[1].0 || w[0].2 != w[1].2,
            "two ranges that should be one at U+{:04X}",
            w[1].0
        );
    }
}

/// The lookup against a plain scan of the table, at both ends of every range and one step outside
/// each.
#[test]
fn the_invisible_lookup_agrees_with_a_scan_of_the_table() {
    use crate::invisible_table::INVISIBLE;
    use crate::lexer::invisible;
    for &(first, last, _) in INVISIBLE {
        for code in [first - 1, first, last, last + 1] {
            let Some(c) = char::from_u32(code) else {
                continue;
            };
            let scanned = INVISIBLE
                .iter()
                .find(|&&(a, b, _)| a <= code && code <= b)
                .map(|&(_, _, class)| class);
            assert_eq!(invisible(c), scanned, "U+{code:04X}");
        }
    }
}

/// Each class by representatives and by the ends of several of its ranges, with the visible
/// neighbors of those ends. These are facts of Unicode 15.1.0 written here by hand, so a fault in
/// the generator does not pass by agreeing with itself.
#[test]
fn each_class_of_invisible_character_is_recognized() {
    use crate::lexer::Invisible::{self, *};
    use crate::lexer::{forbidden, invisible, is_forbidden};
    let classes: [(Invisible, &[u32]); 6] = [
        (
            Format,
            &[
                0xAD, 0x600, 0x605, 0x61C, 0x6DD, 0x180E, 0x200B, 0x200F, 0x202A, 0x202E, 0x2060,
                0x2064, 0x2066, 0x206F, 0xFEFF, 0xFFF9, 0xFFFB, 0x110BD, 0x13430, 0x1343F, 0x1BCA0,
                0x1BCA3, 0x1D173, 0x1D17A, 0xE0001, 0xE0020, 0xE007F,
            ],
        ),
        (
            Ignorable,
            &[
                0x34F, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x180B, 0x180D, 0x180F, 0x3164, 0xFE00,
                0xFE0F, 0xFFA0, 0xE0100, 0xE01EF,
            ],
        ),
        (Blank, &[0x2800, 0xFFFC, 0x13441, 0x13442, 0x16FE4, 0x1D159]),
        (
            RightToLeft,
            &[
                0x5BE, 0x5D0, 0x5EA, 0x608, 0x627, 0x660, 0x669, 0x6FF, 0x710, 0x7C0, 0xFB1D,
                0xFDFC, 0xFE70, 0x10800, 0x1E900, 0x1EE00,
            ],
        ),
        (
            PrivateUse,
            &[0xE000, 0xF8FF, 0xF0000, 0xFFFFD, 0x100000, 0x10FFFD],
        ),
        (
            Unassigned,
            &[
                0x378, 0x2065, 0xFDD0, 0xFDEF, 0xFFF0, 0xFFF8, 0xFFFE, 0xFFFF, 0x1FFFE, 0x323B0,
                0xDFFFF, 0xE0000, 0xE0002, 0xE001F, 0xE0080, 0xE00FF, 0xE01F0, 0xE0FFF, 0x10FFFE,
                0x10FFFF,
            ],
        ),
    ];
    for (class, codes) in classes {
        for &code in codes {
            let c = char::from_u32(code).unwrap();
            assert_eq!(invisible(c), Some(class), "U+{code:04X}");
            assert!(is_forbidden(c));
            let message = forbidden(c).unwrap();
            assert!(message.contains(&format!("U+{code:04X}")), "{message}");
        }
    }
    for code in [
        0x7E, 0xAC, 0xAE, 0x34E, 0x350, 0x377, 0x37A, 0x5BD, 0x606, 0x6F0, 0x2135, 0x2138, 0x115E,
        0x1161, 0x17B3, 0x17B6, 0x2010, 0x2027, 0x2030, 0x2070, 0x27FF, 0x2801, 0x3163, 0x3165,
        0xFDCF, 0xFE10, 0xFFA1, 0xFFFD, 0x1BC9F, 0x1D158, 0x1D15A, 0x1D172, 0x1D17B, 0x323AF,
    ] {
        let c = char::from_u32(code).unwrap();
        assert!(!is_forbidden(c) && forbidden(c).is_none(), "U+{code:04X}");
    }
}

/// White space is the space and the newline. Every other character of Unicode's White_Space and
/// every other control character is refused, by a message that names it.
#[test]
fn white_space_is_the_space_and_the_newline() {
    use crate::lexer::{forbidden, is_forbidden};
    assert!(!is_forbidden(' ') && !is_forbidden('\n'));
    for c in (0..=0x10FFFF).filter_map(char::from_u32) {
        if (c.is_whitespace() || c.is_control()) && c != ' ' && c != '\n' {
            assert!(is_forbidden(c), "{c:?}");
        }
    }
    for (c, says) in [
        ('\t', "tab"),
        ('\r', "carriage return"),
        ('\u{0}', "U+0000"),
        ('\u{1B}', "U+001B"),
        ('\u{85}', "U+0085"),
        ('\u{A0}', "U+00A0"),
        ('\u{1680}', "U+1680"),
        ('\u{200A}', "U+200A"),
        ('\u{2028}', "U+2028"),
        ('\u{3000}', "U+3000"),
    ] {
        let message = forbidden(c).unwrap();
        assert!(message.contains(says), "{message}");
    }
}

/// [`crate::lexer::forbidden_what`] is the first clause of the message, in each of its eleven forms.
#[test]
fn which_character_it_is_without_the_advice() {
    use crate::invisible_table::UNICODE_VERSION as version;
    use crate::lexer::{forbidden, forbidden_what};
    for (c, what) in [
        ('\t', "tab character (U+0009)".to_string()),
        ('\r', "carriage return (U+000D)".to_string()),
        ('\u{feff}', "byte-order mark (U+FEFF)".to_string()),
        ('\u{202e}', "format control U+202E".to_string()),
        ('\u{34f}', "invisible character U+034F".to_string()),
        ('\u{2800}', "blank character U+2800".to_string()),
        ('\u{e000}', "private-use code point U+E000".to_string()),
        (
            '\u{ffff}',
            format!(
                "U+FFFF is not a character in Unicode {version}, the version antt reads text by"
            ),
        ),
        ('\u{5d0}', "right-to-left character U+05D0".to_string()),
        ('\u{1}', "control character U+0001".to_string()),
        ('\u{a0}', "whitespace character U+00A0".to_string()),
    ] {
        assert_eq!(
            forbidden_what(c),
            Some(what.clone()),
            "U+{:04X}",
            u32::from(c)
        );
        // it is how the whole message begins, and the message goes on
        let whole = forbidden(c).unwrap();
        assert!(
            whole.starts_with(&what) && whole.len() > what.len(),
            "{whole}"
        );
    }
    assert_eq!(forbidden_what('a'), None);
    assert_eq!(forbidden_what('\n'), None);
}

/// A core text with a forbidden character anywhere in it is refused at that character, and admits
/// nothing: in a name, a reserved word, a number, a quoted name, between tokens, in a comment of
/// either kind, inside the two characters that end a block comment, before the first declaration
/// and after the last.
#[test]
fn a_core_text_with_a_forbidden_character_is_refused_wherever_it_stands() {
    // `·` marks where the character goes
    let places = [
        "A· : Type 1\nA· = Type 0\n",
        "·A : Type 1\n",
        "A : Ty·pe 1\nA = Type 0\n",
        "A : Type 1·\nA = Type 0\n",
        "\"A·\" : Type 1\n\"A·\" = Type 0\n",
        "A :· Type 1\nA = Type 0\n",
        "A : Type 1\nA =·Type 0\n",
        "A : Type 1 -- a · comment\nA = Type 0\n",
        "A : Type 1 {- a · comment -}\nA = Type 0\n",
        "A : Type 1\n{- hidden -·}\nA = Type 0\n{- -}\n",
        "-- a · header\nA : Type 1\nA = Type 0\n",
        "{- a · header -}\nA : Type 1\nA = Type 0\n",
        "·\nA : Type 1\nA = Type 0\n",
        " ·\nA : Type 1\nA = Type 0\n",
        "A : Type 1\nA = Type 0\n-- the · end",
        "A : Type 1\nA = Type 0\n·",
    ];
    let characters = [
        '\u{1D173}',
        '\u{202E}',
        '\u{200B}',
        '\u{FE0F}',
        '\u{2800}',
        '\u{E000}',
        '\u{378}',
        '\u{FFFF}',
        '\u{E0080}',
        '\u{5D0}',
        '\t',
        '\r',
        '\u{1B}',
        '\u{A0}',
        '\u{200A}',
        '\u{2028}',
    ];
    for place in places {
        for c in characters {
            let src = place.replace('·', &c.to_string());
            let at = src.find(c).unwrap();
            let mut s = session(antt_terms::StackBudget::UNLIMITED);
            let e = s.load(&src).expect_err("accepted");
            assert_eq!(e.kind, FrontErrorKind::Parse, "{src:?}");
            assert_eq!(
                e.span,
                Some((at, at + c.len_utf8())),
                "{src:?}: {}",
                e.message
            );
            assert_eq!(e.message, crate::lexer::forbidden(c).unwrap(), "{src:?}");
            assert!(s.items().is_empty(), "{src:?} admitted something");
        }
        // the same text without the character is in order, or at least is not refused for one
        let plain = place.replace('·', "");
        if let Err(e) = load(&plain) {
            assert!(!e.message.contains("U+"), "{plain:?}: {}", e.message);
        }
    }
}

/// Before the first declaration stand comments and blank lines only. Anything else there belongs to
/// no declaration and is refused where it starts.
#[test]
fn text_before_the_first_declaration_is_read() {
    for (src, at, span) in [
        (
            "  bad : Type 0\n  bad = Type 0\nA : Type 1\nA = Type 0\n",
            (1, 3),
            (2, 5),
        ),
        (
            "-- c\n\n bad : Type 0\nA : Type 1\nA = Type 0\n",
            (3, 2),
            (7, 10),
        ),
        ("  bad : Type 0\n", (1, 3), (2, 5)),
        // (the span is the whole token's, and ends on a character boundary)
        ("  ℕ : Type 1\nA : Type 1\nA = Type 0\n", (1, 3), (2, 5)),
        (
            "{- c -} bad : Type 0\nA : Type 1\nA = Type 0\n",
            (1, 9),
            (8, 11),
        ),
        ("{- never closed\nA : Type 1\nA = Type 0\n", (1, 1), (0, 1)),
    ] {
        let mut s = session(antt_terms::StackBudget::UNLIMITED);
        let e = s.load(src).expect_err("accepted");
        assert_eq!(
            (e.kind, e.pos, e.span),
            (FrontErrorKind::Parse, Some(at), Some(span)),
            "{src:?}: {}",
            e.message
        );
        assert!(s.items().is_empty(), "{src:?} admitted something");
    }
    for src in [
        "",
        "\n\n",
        "-- c\n  -- d\n{- e\n f -}\n  {- g -}\n",
        "-- c\n  -- d\n{- e\n f -}\n\nA : Type 1\nA = Type 0\n",
    ] {
        load(src).unwrap_or_else(|e| panic!("{src:?}: {}", e.message));
    }
}

/// The lexer refuses the same characters by itself, for a caller that has not run
/// `check_characters`: none is part of a name or is skipped as white space.
#[test]
fn the_core_lexer_takes_no_forbidden_character_into_a_token() {
    use crate::lexer::{forbidden, lex};
    for c in [
        '\u{1D173}',
        '\u{2800}',
        '\u{E000}',
        '\u{378}',
        '\u{5D0}',
        '\t',
        '\u{A0}',
    ] {
        for src in [
            format!("A{c}"),
            format!("{c}A"),
            format!("A {c} B"),
            format!("x.f{c}"),
            format!("\"A{c}\""),
            format!("x.\"f{c}\""),
        ] {
            let e = lex(&src, 0, src.len()).expect_err("lexed");
            let at = src.find(c).unwrap();
            assert_eq!(
                (e.message, e.span),
                (forbidden(c).unwrap(), Some((at, at + c.len_utf8()))),
                "{src:?}"
            );
        }
    }
}

/// Every character of every antt text in `lib/` and `port/`, comments included, is one a text may
/// hold: the rule refuses what cannot be seen, not what mathematics is written in.
#[test]
fn the_libraries_hold_no_forbidden_character() {
    fn walk(dir: &std::path::Path, texts: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, texts);
            } else if path.extension().is_some_and(|e| e == "antt") {
                texts.push(path);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut texts = Vec::new();
    walk(&root.join("lib"), &mut texts);
    walk(&root.join("port"), &mut texts);
    assert!(texts.len() > 500, "only {} texts found", texts.len());
    for path in texts {
        let text = std::fs::read_to_string(&path).unwrap();
        if let Err(e) = crate::lexer::check_characters(&text) {
            panic!("{}:{:?}: {}", path.display(), e.pos, e.message);
        }
    }
}

// ============================================================ admission on trust
// (antt_terms::trust; `Session::load_trusted`, the text-format twin of `load_items_trusted`,
// which antt-elab's artifact loader uses for a file of the cache)

const TRUSTED: &str = "\
data ℕ : Type 0 where
  zero : ℕ
  suc  : ℕ → ℕ

data Even | Odd : Type 0 where
  ezero : Even
  esuc : Odd → Even
  osuc : Even → Odd

record Pair {ℓ} (A : Type ℓ) : Type ℓ where
  fst : A
  snd : A

data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [i = 0 ↦ base | i = 1 ↦ base]

data Vec (A : Type 0) : ℕ → Type 0 where
  vnil  : Vec A zero
  vcons : (m : ℕ) → A → Vec A m → Vec A (suc m)

add : ℕ → ℕ → ℕ
add = λ m n. elim ℕ {0} (λ _. ℕ) n (λ k ih. suc ih) m

two : ℕ
two = suc (suc zero)

four : ℕ
four = add two two

EqN : ℕ → ℕ → Type 1
EqN = λ m n. (P : ℕ → Type 0) → P m → P n

pf : EqN four (suc (suc (suc (suc zero))))
pf = λ P p. p

swap {ℓ} : (A : Type ℓ) → Pair {ℓ} A → Pair {ℓ} A
swap = λ A p. record {fst = p.snd; snd = p.fst}
";

fn load_trusted(src: &str) -> Result<Session, crate::FrontError> {
    let mut s = session(antt_terms::StackBudget::UNLIMITED);
    s.load_trusted(
        src,
        antt_terms::trust::TrustedAdmission::granted_by_the_user(),
    )?;
    Ok(s)
}

/// `Session::load_trusted` installs exactly the table `Session::load` installs — the same items in
/// the same order with the same interface, body and declaration hashes (what LATER items' traces
/// record of them, so an item checked against a trusted import reads what it would have read
/// against a checked one) — every one of them marked `Admission::Trusted` and counted by the
/// session, the prelude's and a checked load's marked `Checked`; and it runs no CHECK task (the
/// scope pass's own is not reported): the timings record no steps and no reads.
#[test]
fn trusted_admission_installs_what_a_check_installs_without_checking() {
    use antt_terms::trust::Admission;
    let checked = load(TRUSTED).unwrap();
    let trusted = load_trusted(TRUSTED).unwrap();
    let (gc, gt) = (checked.globals(), trusted.globals());
    assert_eq!(gc.defs().len(), gt.defs().len());
    for (c, t) in gc.defs().iter().flatten().zip(gt.defs().iter().flatten()) {
        assert_eq!(c.name, t.name);
        assert_eq!(hashes_of(gc, c), hashes_of(gt, t), "{}", c.name);
        assert_eq!(c.level_params, t.level_params);
        assert_eq!(c.mentions, t.mentions, "{}", c.name);
    }
    assert_eq!(gc.datas().len(), 4);
    for (c, t) in gc.datas().iter().flatten().zip(gt.datas().iter().flatten()) {
        assert_eq!(
            gc.data_hash(c.id),
            gt.data_hash(t.id),
            "{}",
            c.sorts[0].name
        );
        assert_eq!(c.mentions, t.mentions);
        assert_eq!(
            (c.admission, t.admission),
            (Admission::Checked, Admission::Trusted)
        );
        assert!(t.trace.reads.is_empty());
    }
    assert_eq!(gc.records().len(), 1);
    for (c, t) in gc
        .records()
        .iter()
        .flatten()
        .zip(gt.records().iter().flatten())
    {
        assert_eq!(gc.record_hash(c.id), gt.record_hash(t.id));
        assert_eq!(
            (c.admission, t.admission),
            (Admission::Checked, Admission::Trusted)
        );
    }
    // the file's own definitions are trusted; the prelude's, admitted when the session opened,
    // were checked — in both sessions
    let own: Vec<&str> = trusted
        .items()
        .iter()
        .filter_map(|i| match i {
            crate::Item::Def(d) => Some(&*gt.def(*d).unwrap().name),
            _ => None,
        })
        .collect();
    assert_eq!(own, ["add", "two", "four", "EqN", "pf", "swap"]);
    for d in gt.defs().iter().flatten() {
        let expect = if own.contains(&&*d.name) {
            Admission::Trusted
        } else {
            Admission::Checked
        };
        assert_eq!(d.admission, expect, "{}", d.name);
        if d.admission.is_trusted() {
            assert!(
                d.trace.reads.is_empty(),
                "{}: nothing was read — nothing ran",
                d.name
            );
        }
    }
    assert!(
        gc.defs()
            .iter()
            .flatten()
            .all(|d| d.admission == Admission::Checked)
    );
    assert_eq!(gt.admitted_on_trust(), own.len() + 4 + 1);
    assert_eq!(gc.admitted_on_trust(), 0);
    // no task ran: no steps, no reads; the checked load's proof by computation took steps and
    // unfolded `four`
    assert!(
        trusted
            .timings()
            .iter()
            .all(|t| t.steps == 0 && t.bodies.is_empty() && t.interfaces.is_empty())
    );
    let pf = checked.timings().iter().find(|t| t.name == "pf").unwrap();
    assert!(
        pf.steps > 0 && pf.bodies.iter().any(|b| b == "four"),
        "{pf:?}"
    );
}

/// What admission on trust still refuses, and what it does not. A name already taken is refused
/// with the check's own words (the session's tables would otherwise hold two items of one name);
/// a text that does not scope admits nothing, as under a check. But an ILL-TYPED definition —
/// `Type 0` claimed to be a natural number — which the check rejects, is ADMITTED on trust: that
/// is the trust, and why the grant is made only where a user asked for it. NOT admitted are the
/// two malformations this front end lets through to the kernel — a written hole `?` and an item
/// given the wrong number of level arguments: the kernel's scope pass, the one pass a trusted
/// item still gets, refuses them with a check's kind and words (docs/soundness-ledger.md I13:
/// well-scoped is established at load, well-typed is what is trusted).
#[test]
fn trusted_admission_refuses_taken_names_and_believes_types() {
    let ill = format!("{NAT}bad : ℕ\nbad = Type 0\n");
    let (k, _) = kind(&ill);
    assert_eq!(k, FrontErrorKind::Kernel(ErrorKind::TypeMismatch));
    let s = load_trusted(&ill).expect("admitted on trust, unchecked");
    assert_eq!(s.type_of("bad", StackBudget::UNLIMITED).unwrap(), "ℕ");
    assert!(
        s.globals()
            .def(s.globals().lookup("bad").unwrap())
            .unwrap()
            .admission
            .is_trusted()
    );
    let hole = "h : Type 1\nh = ?\n";
    let arity = "T {ℓ} : Type (ℓ + 1)\nT = Type ℓ\n\nnoLevels : Type 1\nnoLevels = T\n";
    let in_sig = "T {ℓ} : Type (ℓ + 1)\nT = Type ℓ\n\ndata D : Type 1 where\n  mk : T → D\n";
    let in_rec = "T {ℓ} : Type (ℓ + 1)\nT = Type ℓ\n\nrecord R : Type 1 where\n  f : T\n";
    for (src, k) in [
        (hole, ErrorKind::MetaInKernel),
        (arity, ErrorKind::LevelArity),
        (in_sig, ErrorKind::LevelArity),
        (in_rec, ErrorKind::LevelArity),
    ] {
        let (by_check, by_trust) = (load(src).err(), load_trusted(src).err());
        let (by_check, by_trust) = (by_check.expect("refused"), by_trust.expect("refused"));
        assert_eq!(by_check.kind, FrontErrorKind::Kernel(k), "{src}");
        assert_eq!(by_trust.kind, by_check.kind, "{src}");
    }
    // a taken name: the same refusal either way, nothing after it admitted
    let dup = format!("{NAT}two : ℕ\ntwo = zero\nfive : ℕ\nfive = suc four\n");
    let by_check = load(&dup).err().expect("refused");
    let by_trust = load_trusted(&dup).err().expect("refused");
    assert_eq!(by_check.kind, by_trust.kind);
    assert_eq!(by_check.message, by_trust.message);
    let mut s = session(antt_terms::StackBudget::UNLIMITED);
    let _ = s.load_trusted(
        &dup,
        antt_terms::trust::TrustedAdmission::granted_by_the_user(),
    );
    assert!(s.globals().lookup("four").is_some() && s.globals().lookup("five").is_none());
    // likewise a data declaration whose constructor (or sort) bears a taken name, and a
    // definition named like an installed constructor: the data signature's name rule is the
    // check's (`DataSig::first_unavailable_name`), shared, not re-implemented
    for dup in [
        format!("{NAT}data B : Type 0 where\n  add : B\n"),
        format!("{NAT}data two : Type 0 where\n  tt : two\n"),
        format!("{NAT}suc : ℕ\nsuc = zero\n"),
    ] {
        let (by_check, by_trust) = (load(&dup).err(), load_trusted(&dup).err());
        let (by_check, by_trust) = (by_check.expect("refused"), by_trust.expect("refused"));
        assert_eq!(
            by_check.kind,
            FrontErrorKind::Kernel(ErrorKind::DuplicateDefinition),
            "{dup}"
        );
        assert_eq!(
            (by_check.kind, &by_check.message),
            (by_trust.kind, &by_trust.message)
        );
    }
    // a text that does not scope admits nothing past the error
    let unbound = format!("{NAT}six : ℕ\nsix = suc fivv\n");
    assert_eq!(
        load_trusted(&unbound).err().expect("refused").kind,
        FrontErrorKind::UnboundName
    );
}

// ============================================================ the binary form of a module's items
// (`crate::binary`; what a checked-module artifact's body holds — antt-elab's `artifact.rs`)

use crate::{Item, Pool, Schedule};

/// A session's admitted items, as the artifact writer lists them.
fn item_refs(s: &Session) -> Vec<antt_terms::globals::ItemRef> {
    use antt_terms::globals::ItemRef;
    s.items()
        .iter()
        .map(|it| match *it {
            Item::Def(d) => ItemRef::Def(d),
            Item::Data(x) => ItemRef::Data(x),
            Item::Record(r) => ItemRef::Record(r),
        })
        .collect()
}

fn encode_session(s: &Session) -> Vec<u8> {
    crate::binary::encode(s.globals(), &item_refs(s), &|x| s.data_sig(x).cloned())
        .expect("encodable")
}

/// The writer's check of `bytes` against every item of the session they were encoded from.
fn read_back_in(s: &Session, bytes: &[u8]) -> Result<(), crate::binary::NotReadBack> {
    crate::binary::read_back(
        bytes,
        s.globals(),
        &item_refs(s),
        &|x| s.data_sig(x).cloned(),
        "",
    )
}

/// The hashes of the interface and of the body of `d`, a definition that `g` holds.
fn hashes_of(
    g: &antt_terms::Globals,
    d: &antt_terms::globals::Def,
) -> (crate::hash::Digest, crate::hash::Digest) {
    let id = g.lookup(&d.name).expect("held");
    (
        g.iface_hash(id).expect("held"),
        g.body_hash(id).expect("held"),
    )
}

/// A table of hashes makes a hash when it is first asked for, keeps it, and gives what is made anew: of every item of a
/// session, so no two items share a place in the table.
#[test]
fn a_kept_hash_is_made_once_and_is_the_one_made_anew() {
    use antt_terms::syntax::{DataId, DefId, RecordId};
    let session = load(TRUSTED).unwrap();
    let (g, kept) = (session.globals(), crate::digest::Digests::default());
    let hashes = kept.of(g);
    assert_eq!(kept.kept(), 0);
    let mut asked = 0;
    for _ in 0..2 {
        for d in (0..g.defs().len() as u32).map(DefId) {
            assert_eq!(hashes.iface_hash(d), g.iface_hash(d), "{d:?}");
            assert_eq!(hashes.body_hash(d), g.body_hash(d), "{d:?}");
        }
        for x in (0..g.datas().len() as u32).map(DataId) {
            assert_eq!(hashes.data_hash(x), g.data_hash(x), "{x:?}");
        }
        for r in (0..g.records().len() as u32).map(RecordId) {
            assert_eq!(hashes.record_hash(r), g.record_hash(r), "{r:?}");
        }
        let items = g.datas().iter().flatten().count() + g.records().iter().flatten().count();
        let all = 2 * g.defs().iter().flatten().count() + items;
        assert!(all > 20 && (asked == 0 || asked == all), "{asked}, {all}");
        assert_eq!(kept.kept(), all);
        asked = all;
    }
    assert_eq!(hashes.iface_hash(DefId(u32::MAX)), None);
    assert_eq!(kept.kept(), asked);
}

/// Hashes that other threads make ahead are those that are made when asked for, with bound names and without.
#[test]
fn hashes_made_ahead_are_those_made_when_asked_for() {
    use crate::digest::Digests;
    use antt_terms::syntax::{DataId, DefId, RecordId};
    let session = load(TRUSTED).unwrap();
    let g = session.globals();
    for table in [Digests::default, Digests::with_bound_names] {
        let (early, late) = (table(), table());
        let (ahead, items) = (&early.ahead(g), &Vec::from_iter(g.item_refs()));
        let make =
            |n| (items.iter().skip(n).step_by(3)).for_each(|it| _ = ahead.of(&ahead.terms(), *it));
        std::thread::scope(|s| (0..3).for_each(|n| _ = s.spawn(move || make(n))));
        let made = early.kept();
        let all = |of: crate::digest::DigestsOf<'_>| {
            let ids = |n: usize| 0..n as u32;
            let defs = ids(g.defs().len()).map(DefId);
            let defs = defs.flat_map(|d| [of.iface_hash(d), of.body_hash(d)]);
            let datas = ids(g.datas().len()).map(|x| of.data_hash(DataId(x)));
            let records = ids(g.records().len()).map(|r| of.record_hash(RecordId(r)));
            defs.chain(datas).chain(records).collect::<Vec<_>>()
        };
        assert_eq!(all(early.of(g)), all(late.of(g)));
        assert!(made > 20 && made == late.kept() && made == early.kept());
    }
}

/// A content hash leaves the names of bound variables out, and a cache's hash covers them: at each form of term that binds a name, and in
/// each of the four hashes of an item.
#[test]
fn a_caches_hash_tells_bound_names_apart_and_a_content_hash_does_not() {
    use crate::digest::{BoundNamesToo, Digests, hash_term};
    use antt_terms::syntax::{DataId, Ix, Name, RecordId, Tm};
    let session = load(TRUSTED).unwrap();
    let g = session.globals();
    let ts = g.terms();
    let v = ts.add(Tm::Var(Ix(0)));
    let forms: [(&str, &dyn Fn(Name) -> Tm); 8] = [
        ("Let", &|x| Tm::Let(x, v, v, v)),
        ("Pi", &|x| Tm::Pi(x, v, v)),
        ("Lam", &|x| Tm::Lam(x, v)),
        ("Bind", &|x| Tm::Bind(x, v)),
        ("ILam", &|x| Tm::ILam(x, v)),
        ("CLam", &|x| Tm::CLam(x, v)),
        ("Ext", &|x| Tm::Ext(x, v)),
        ("ExtLam", &|x| Tm::ExtLam(x, v)),
    ];
    for (what, form) in forms {
        let (a, b) = (ts.add(form(ts.name("x"))), ts.add(form(ts.name("y"))));
        assert_eq!(hash_term(ts, g, a), hash_term(ts, g, b), "{what}");
        // (nor where the name is changed in one of two equal parts)
        let pair = |l, r| hash_term(ts, g, ts.add(Tm::App(l, r)));
        assert_eq!(pair(a, a), pair(a, b), "{what}");
        let named = |t| hash_term(ts, &BoundNamesToo(g), t);
        assert_ne!(named(a), named(b), "{what}");
        assert_eq!(named(a), named(ts.add(form(ts.name("x")))), "{what}");
    }
    // (one bound name differs in the type and the body of `f`, in a constructor's type, and in a field's type)
    let text = |x: &str| {
        format!(
            "data D : Type 1 where\n  c : ({x} : Type 0) → D\n\nrecord R : Type 1 where\n  a : ({x} : Type 0) → Type 0\n\nf : ({x} : Type 0) → Type 0\nf = λ {x}. {x}\n"
        )
    };
    let (one, other) = (load(&text("x")).unwrap(), load(&text("y")).unwrap());
    let hashes = |kept: &Digests, s: &Session| {
        let (g, of) = (s.globals(), kept.of(s.globals()));
        let f = g.lookup("f").expect("declared");
        let last = |n: usize| n as u32 - 1;
        [
            of.iface_hash(f),
            of.body_hash(f),
            of.data_hash(DataId(last(g.datas().len()))),
            of.record_hash(RecordId(last(g.records().len()))),
        ]
        .map(|h| h.expect("held"))
    };
    assert_eq!(
        hashes(&Digests::default(), &one),
        hashes(&Digests::default(), &other)
    );
    let named = |s| hashes(&Digests::with_bound_names(), s);
    for (k, (a, b)) in named(&one).iter().zip(named(&other)).enumerate() {
        assert_ne!(*a, b, "hash {k}");
    }
    assert_eq!(named(&one), named(&load(&text("x")).unwrap()));
}

/// An id says which item only within its session, so a table that has been asked about one session refuses another.
#[test]
#[should_panic(expected = "a session other than its own")]
fn a_table_of_hashes_serves_one_session() {
    let (one, other) = (load(TRUSTED).unwrap(), load(TRUSTED).unwrap());
    let kept = crate::digest::Digests::default();
    let first = antt_terms::syntax::DefId(0);
    assert!(kept.of(one.globals()).iface_hash(first).is_some());
    let _ = kept.of(other.globals());
}

/// Two sessions hold THE SAME items: same names in the same order with the same interface, body
/// and declaration hashes, level arities and mentions — what a later item's trace would record
/// of either.
fn assert_same_items(a: &Session, b: &Session, what: &str) {
    let (ga, gb) = (a.globals(), b.globals());
    assert!(ga.item_refs().eq(gb.item_refs()), "{what}: the items held");
    assert_eq!(ga.defs().len(), gb.defs().len(), "{what}: definitions");
    for (x, y) in ga.defs().iter().flatten().zip(gb.defs().iter().flatten()) {
        assert_eq!(x.name, y.name, "{what}");
        assert_eq!(hashes_of(ga, x), hashes_of(gb, y), "{what}: {}", x.name);
        assert_eq!(x.level_params, y.level_params, "{what}: {}", x.name);
        assert_eq!(x.level_names, y.level_names, "{what}: {}", x.name);
        assert_eq!(x.mentions, y.mentions, "{what}: {}", x.name);
    }
    assert_eq!(
        ga.datas().len(),
        gb.datas().len(),
        "{what}: data declarations"
    );
    for (x, y) in ga.datas().iter().flatten().zip(gb.datas().iter().flatten()) {
        assert_eq!(x.sorts.len(), y.sorts.len(), "{what}");
        assert_eq!(x.sorts[0].name, y.sorts[0].name, "{what}");
        assert_eq!(
            ga.data_hash(x.id),
            gb.data_hash(y.id),
            "{what}: {}",
            x.sorts[0].name
        );
        assert_eq!(x.mentions, y.mentions, "{what}: {}", x.sorts[0].name);
        let cons = |d: &antt_terms::data::DataDecl| {
            d.cons.iter().map(|c| c.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(cons(x), cons(y), "{what}");
    }
    assert_eq!(ga.records().len(), gb.records().len(), "{what}: records");
    for (x, y) in ga
        .records()
        .iter()
        .flatten()
        .zip(gb.records().iter().flatten())
    {
        assert_eq!(x.name, y.name, "{what}");
        assert_eq!(
            ga.record_hash(x.id),
            gb.record_hash(y.id),
            "{what}: {}",
            x.name
        );
        assert_eq!(x.mentions, y.mentions, "{what}: {}", x.name);
    }
}

/// encode ∘ decode is the identity on what the kernel sees: every accept fixture's items, encoded
/// from the session that checked them and loaded into a fresh session, are re-checked by the
/// kernel and come out as the SAME items (hashes included); the bytes, which hold the sharing, are a
/// function of the items (encoding the re-loaded session gives the same bytes); and the audit
/// listing decodes them standalone.
#[test]
fn the_binary_form_round_trips_every_fixture() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/accept");
    let mut files = Vec::new();
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out)
            } else if p.extension().is_some_and(|x| x == "antt") {
                out.push(p)
            }
        }
    }
    walk(&root, &mut files);
    assert!(!files.is_empty());
    let pool = Pool::new(2);
    for path in files {
        let src = std::fs::read_to_string(&path).unwrap();
        let first = load(&src).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let bytes = encode_session(&first);
        assert_eq!(&bytes[..4], crate::binary::MAGIC);
        let arena = first.globals().terms().final_lengths();
        read_back_in(&first, &bytes)
            .unwrap_or_else(|e| panic!("{}: the bytes do not read back: {e}", path.display()));
        assert_eq!(
            first.globals().terms().final_lengths(),
            arena,
            "{}: the read-back left something in the arena",
            path.display()
        );
        // (a session takes a definition with no body only if it is told which: here, the text's axioms)
        let axioms = first.globals().trust_report().assumed;
        let axioms = axioms.iter().map(|name| name.to_string()).collect();
        let mut second = session(antt_terms::StackBudget::UNLIMITED)
            .taking_bodyless(crate::binary::Bodyless::Exactly(axioms));
        second
            .load_items(&bytes, "", &pool, Schedule::Fifo)
            .unwrap_or_else(|e| panic!("{}: the bytes do not load: {e}", path.display()));
        assert_same_items(&first, &second, &path.display().to_string());
        assert_eq!(
            encode_session(&second),
            bytes,
            "{}: re-encoding the loaded items gives other bytes",
            path.display()
        );
        let listing = print_listing(&bytes)
            .unwrap_or_else(|e| panic!("{}: the listing: {e}", path.display()));
        assert!(!listing.is_empty() || first.items().is_empty());
    }
}

/// The definitions that one load reads share their equal nodes, but for their roots and what stands under a binder. Nodes that were two in one definition stay two.
#[test]
fn definitions_that_are_loaded_together_share_what_no_closure_holds() {
    use antt_terms::syntax::Tm;
    let def = |f: &str| {
        format!(
            "{f} : (A : Type 0) → (A → A → A) → A → A\n{f} = λ A. λ g. λ x. g (g x x) (g x x)\n"
        )
    };
    let first = load(&(def("f") + &def("h"))).expect("the text is admitted");
    let mut second = session(antt_terms::StackBudget::UNLIMITED);
    (second.load_items(&encode_session(&first), "", &Pool::new(0), Schedule::Fifo))
        .expect("the bytes load");
    assert_same_items(&first, &second, "two definitions");
    let (g, ts) = (second.globals(), second.globals().terms());
    // the body, what stands under each of its λs, and the two arguments of the outer `g`
    let parts = |f: &str| {
        let body = g.def(g.lookup(f).unwrap()).unwrap().body.term().unwrap();
        let mut own = vec![body];
        while let Tm::Lam(_, under) = ts.get(own[own.len() - 1]) {
            own.push(under);
        }
        let Tm::App(head, right) = ts.get(own[3]) else {
            panic!("an application")
        };
        let Tm::App(_, left) = ts.get(head) else {
            panic!("an application")
        };
        (own, left, right)
    };
    let ((of_f, left, right), (of_h, other_left, other_right)) = (parts("f"), parts("h"));
    assert!(of_f.iter().all(|t| !of_h.contains(t)), "{of_f:?} {of_h:?}");
    assert_eq!((left, right), (other_left, other_right));
    assert_ne!(left, right);
}

/// A binary load that is told the numbers gives them to the definitions as they stand in the bytes: the first, one more for each, and
/// none over the last. What the session prepares afterward gets the number that was named for that, after a body that is refused too. A load
/// that is told nothing leaves every definition the session's number of the moment.
#[test]
fn a_binary_load_numbers_the_definitions_as_it_is_told() {
    use crate::binary::Numbering;
    let src = "a : Type 1\na = Type 0\nb : Type 1\nb = a\nc : Type 1\nc = b\nd : Type 1\nd = c\n";
    let bytes = encode_session(&load(src).expect("the text is admitted"));
    let pool = Pool::new(0);
    let numbers = |s: &Session| -> Vec<u128> {
        let defs = s.globals().defs().iter().flatten();
        (defs.filter(|d| ["a", "b", "c", "d", "e"].contains(&&*d.name)))
            .map(|d| d.unfold_rank)
            .collect()
    };
    let told = Numbering {
        first: 40,
        last: 42,
        after: 7,
    };
    let mut numbered = session(antt_terms::StackBudget::UNLIMITED).numbering(told);
    (numbered.load_items(&bytes, "", &pool, Schedule::Fifo)).expect("the bytes load");
    (numbered.load("e : Type 1\ne = d\n")).expect("a text after them");
    assert_eq!(numbers(&numbered), [40, 41, 42, 42, 7]);
    // (refused: no name begins so)
    let mut refused = session(antt_terms::StackBudget::UNLIMITED).numbering(told);
    (refused.load_items(&bytes, "elsewhere.", &pool, Schedule::Fifo)).expect_err("the names");
    (refused.load("e : Type 1\ne = Type 0\n")).expect("a text after them");
    assert_eq!(numbers(&refused), [7]);
    let mut plain = session(antt_terms::StackBudget::UNLIMITED);
    (plain.load_items(&bytes, "", &pool, Schedule::Fifo)).expect("the bytes load");
    assert_eq!(numbers(&plain), [0; 4]);
}

/// Some items of a body come into a session and not all (`crate::binary::Opened`), in three calls, the later items of the body first where nothing
/// forbids it. What came has the hashes that it has where the whole body is loaded, and the numbers that the caller named; what was not asked
/// for is not there. An item is refused while something that it mentions is missing, and can come once that is in.
#[test]
fn some_items_of_a_body_come_in_without_the_others() {
    use crate::binary::Opened;
    let src = "data D : Type 0 where\n  c : D\n\na : D\na = c\n\nb : D\nb = a\n\nrecord R : Type 0 where\n  f : D\n\nlone : Type 1\nlone = Type 0\n\nr : R → D\nr = λ x. b\n";
    let whole = load(src).expect("the text is admitted");
    let bytes = encode_session(&whole);
    let begins = crate::binary::read_back_with(
        &Default::default(),
        &bytes,
        crate::binary::Source::of(whole.globals()),
        &item_refs(&whole),
        &|x| whole.data_sig(x).cloned(),
        "",
    )
    .expect("the bytes read back");
    // (D, a, b, R, lone, r)
    assert_eq!(begins.len(), 6);
    let grant = || antt_terms::trust::TrustedAdmission::granted_by_the_user();
    let mut some = session(antt_terms::StackBudget::UNLIMITED);
    let mut body = Opened::new(bytes.clone(), begins, some.globals()).expect("the tables read");
    let all_of = |which: &[(usize, u128)]| -> Vec<_> {
        let whole = |&(k, number)| (k, number, crate::binary::Part::Whole);
        which.iter().map(whole).collect()
    };
    // `b` mentions `a`, which is not in
    (some.load_some_items_trusted(&mut body, &all_of(&[(0, 0), (2, 12)]), 7, "", grant()))
        .expect_err("b without a");
    assert!(body.came(0).is_none() && some.globals().lookup_data("D").is_none());
    (some.load_some_items_trusted(&mut body, &all_of(&[(4, 14)]), 7, "", grant())).expect("lone");
    (some.load_some_items_trusted(
        &mut body,
        &all_of(&[(0, 0), (1, 11), (2, 12)]),
        7,
        "",
        grant(),
    ))
    .expect("D, a, b");
    let (g, w) = (some.globals(), whole.globals());
    for (name, number) in [("lone", 14), ("a", 11), ("b", 12)] {
        let (here, there) = (g.lookup(name).expect(name), w.lookup(name).expect(name));
        assert_eq!(g.def(here).expect(name).unfold_rank, number, "{name}");
        assert_eq!(g.iface_hash(here), w.iface_hash(there), "{name}");
        assert_eq!(g.body_hash(here), w.body_hash(there), "{name}");
    }
    assert!(g.lookup("r").is_none() && g.lookup_data("R").is_none());
    assert!(body.came(3).is_none() && body.came(2).is_some());
    // (an item comes once)
    (some.load_some_items_trusted(&mut body, &all_of(&[(1, 11)]), 7, "", grant()))
        .expect_err("a again");
    assert!(body.came(1).is_some());
    (some.load_some_items_trusted(&mut body, &all_of(&[(3, 0), (5, 15)]), 7, "", grant()))
        .expect("R, r");
    let (g, w) = (some.globals(), whole.globals());
    let r = |g: &antt_terms::Globals| g.lookup("r").and_then(|r| g.body_hash(r)).expect("r");
    assert_eq!(r(g), r(w));
    let declared = |g: &antt_terms::Globals, name: &str| match g.lookup_data(name).expect("held") {
        antt_terms::globals::DataName::Sort(s) => g.data_hash(s.data),
        antt_terms::globals::DataName::Record(r) => g.record_hash(r),
    };
    assert_eq!(declared(g, "D"), declared(w, "D"));
    assert_eq!(declared(g, "R"), declared(w, "R"));
}

/// A checked load checks a SEALED constant, and what mentions one, as the text's door does. Each text
/// of `fixtures/reject/sealed` whose fault is one of typing, so that trust admits it, is sent as
/// bytes by a session that took it on trust. `load_items` refuses the bytes at the text's own item
/// with the text's own kind, and admits nothing; `load_items_trusted` takes them as the sender holds
/// them, and the trust report is not clean.
#[test]
fn a_checked_load_refuses_what_the_text_of_a_sealed_constant_is_refused_for() {
    use antt_terms::globals::DefBody;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/reject/sealed");
    let mut files: Vec<_> = (std::fs::read_dir(&dir).unwrap().flatten())
        .map(|e| e.path())
        .collect();
    files.sort();
    let (mut sent, mut at_a_seal) = (0, 0);
    for path in files {
        let what = path.display().to_string();
        let src = std::fs::read_to_string(&path).unwrap();
        let by_text = load(&src)
            .err()
            .unwrap_or_else(|| panic!("{what}: accepted"));
        let Ok(sender) = load_trusted(&src) else {
            continue;
        };
        let bytes = encode_session(&sender);
        let mut checking = session(antt_terms::StackBudget::UNLIMITED);
        let by_bytes = checking
            .load_items(&bytes, "", &Pool::new(0), Schedule::Fifo)
            .err()
            .unwrap_or_else(|| panic!("{what}: a checked load takes the bytes"));
        assert_eq!(
            (&by_bytes.kind, &by_bytes.definition),
            (&by_text.kind, &by_text.definition),
            "{what}: {by_bytes}"
        );
        assert!(
            checking.items().is_empty(),
            "{what}: something was admitted"
        );
        let mut trusting = session(antt_terms::StackBudget::UNLIMITED);
        trusting
            .load_items_trusted(
                &bytes,
                "",
                antt_terms::trust::TrustedAdmission::granted_by_the_user(),
            )
            .unwrap_or_else(|e| panic!("{what}: on trust: {e}"));
        assert_same_items(&sender, &trusting, &what);
        assert!(
            !(trusting.globals().trust_report()).is_clean_under::<judged::Decides>(),
            "{what}"
        );
        let g = sender.globals();
        let refused = by_text.definition.as_deref().and_then(|n| g.lookup(n));
        sent += 1;
        at_a_seal += usize::from(
            refused.is_some_and(|d| g.def(d).expect("admitted").body == DefBody::Sealed),
        );
    }
    println!(
        "SEALED-LOAD: {sent} texts sent as bytes, {at_a_seal} of them refused at a sealed constant"
    );
    assert!(
        sent >= 15 && at_a_seal >= 3,
        "{sent} texts sent, {at_a_seal} refused at a sealed constant: have the fixtures moved?"
    );
}

/// `axiom name {levels} : type` is one whole declaration of core text. The kernel's trust report names it, what comes after is checked
/// against its type, and the print of the session is a text that reads back to the same print. As a bare name the word is
/// refused, and between quotes it is a name.
#[test]
fn an_axiom_is_read_and_printed_and_read_back() {
    let text = "axiom A : Type 1\n\naxiom pick {α β} : (X : Type α) → (Y : Type β) → X → X\n\nuses : A → A\nuses = λ a. (pick {1, 2}) A (Type 1) a\n";
    let session = load(text).expect("it is admitted");
    let assumed = session.globals().trust_report().assumed;
    let names: Vec<&str> = assumed.iter().map(|n| &**n).collect();
    assert_eq!(names, ["A", "pick"]);
    let stack = antt_terms::StackBudget::UNLIMITED;
    let printed = session.print_all(stack).expect("it is printed");
    assert!(
        printed.contains("axiom A : Type 1\n") && printed.contains("axiom pick {α β} : "),
        "{printed}"
    );
    let again = load(&printed).expect("the print is admitted");
    assert_eq!(again.print_all(stack).expect("it is printed"), printed);
    let pick = session.globals().lookup("pick").expect("declared");
    let alone = crate::session::print_def(session.globals(), pick, stack);
    assert!(
        alone
            .expect("no limit")
            .expect("held")
            .starts_with("axiom pick {α β} : ")
    );
    // an equation after it has no signature; the word is no name, and quoted it is one
    for refused in [
        "axiom a : Type 1\na = Type 0\n",
        "axiom : Type 1\naxiom = Type 0\n",
        "f : (axiom : Type 0) → Type 0\nf = λ x. x\n",
        "axiom a = Type 0\n",
        "axiom sealed a : Type 1\n",
    ] {
        let e = load(refused)
            .err()
            .unwrap_or_else(|| panic!("admitted: {refused}"));
        assert_eq!(e.kind, FrontErrorKind::Parse, "{refused}: {e}");
    }
    let quoted = load("\"axiom\" : Type 1\n\"axiom\" = Type 0\n").expect("a name like any other");
    let printed = quoted.print_all(stack).expect("it is printed");
    assert!(printed.starts_with("\"axiom\" : Type 1\n"), "{printed}");
    // (a listing's tokens are core text's, so there too the name stands between quotes)
    let g = quoted.globals();
    let item = antt_terms::globals::ItemRef::Def(g.lookup("axiom").expect("declared"));
    let bytes = crate::binary::encode(g, &[item], &|_| None).expect("encodable");
    let listing = print_listing(&bytes).expect("the listing");
    assert!(
        listing.contains("\"axiom\" : ") && listing.contains("\"axiom\" = "),
        "{listing}"
    );
}

/// Another hand takes the second item's name between a load's admission and its installing. The load is refused, and lists the first item, which is in.
#[test]
fn a_name_that_another_hand_takes_meanwhile_refuses_the_load() {
    use antt_terms::globals::ItemRef;
    let grant = antt_terms::trust::TrustedAdmission::granted_by_the_user;
    let from = load("A : Type 1\nA = Type 0\n\nB : Type 1\nB = Type 0\n").unwrap();
    let bytes = |names: &[&str]| {
        let g = from.globals();
        let items = Vec::from_iter(names.iter().map(|it| ItemRef::Def(g.lookup(it).unwrap())));
        crate::binary::encode(g, &items, &|_| None).expect("encodable")
    };
    let mut g = session(StackBudget::UNLIMITED).into_globals();
    let (other, b) = (g.hand(), bytes(&["B"]));
    crate::session::MEANWHILE.set(Some(Box::new(move || {
        (Session::on_globals(other).load_items_trusted(&b, "", grant())).expect("its name is free");
    })));
    let mut s = Session::on_globals(g);
    let e = (s.load_items_trusted(&bytes(&["A", "B"]), "", grant())).expect_err("refused");
    assert_eq!((e.definition.as_deref(), s.items().len()), (Some("B"), 1));
    assert!(s.globals().lookup("A").is_some() && s.globals().lookup("B").is_some());
}

/// A definition with NO body (an assumption: what `antt check --allow-holes` admits a declaration
/// with holes by) travels in the bytes, with an item checked against it. A session reads it only
/// if told to take such items; any other refuses the whole body and admits nothing. However
/// it comes in, the kernel's trust report names it.
#[test]
fn a_definition_with_no_body_is_read_only_by_a_session_told_to_take_it() {
    use crate::binary::Bodyless;
    use antt_terms::globals::{DefBody, ItemRef};
    use antt_terms::syntax::Tm;
    // `A : Type 1 = Type 0`, `h : A` with no body, `u : A = h`
    let mut g = load("A : Type 1\nA = Type 0\n").unwrap().into_globals();
    let first = g.defs().len() - 1;
    let a = g.lookup("A").unwrap();
    let a_tm = g.terms().add(Tm::Def(a, g.terms().level_args(&[])));
    let h = g.add_assumed_definition("h", &[], a_tm).unwrap();
    let h_tm = g.terms().add(Tm::Def(h, g.terms().level_args(&[])));
    let u = g.add_definition("u", &[], a_tm, h_tm).unwrap();
    let items = [ItemRef::Def(a), ItemRef::Def(h), ItemRef::Def(u)];
    let bytes = crate::binary::encode(&g, &items, &|_| None).expect("encodable");
    crate::binary::read_back(&bytes, &g, &items, &|_| None, "").expect("reads back");
    let listing = print_listing(&bytes).expect("the listing");
    assert!(
        listing.contains("-- h: assumed") && !listing.contains("h = "),
        "{listing}"
    );
    let grant = antt_terms::trust::TrustedAdmission::granted_by_the_user;
    let names = |l: &[std::sync::Arc<str>]| l.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    for trusted in [false, true] {
        let load_into = |s: &mut Session| match trusted {
            false => s.load_items(&bytes, "", &Pool::new(0), Schedule::Fifo),
            true => s.load_items_trusted(&bytes, "", grant()),
        };
        // not told to: refused whole, by name
        let mut plain = session(antt_terms::StackBudget::UNLIMITED);
        let e = load_into(&mut plain).expect_err("refused");
        assert!(
            e.message.contains(
                "`h` is a definition with no body, and nothing reports it as an axiom or as having holes"
            ),
            "{}",
            e.message
        );
        assert!(plain.items().is_empty() && plain.globals().lookup("A").is_none());
        assert!((plain.globals().trust_report()).is_clean_under::<judged::Decides>());
        // told to take others, or more: refused whole as well
        for (reported, why) in [
            (
                vec![],
                "`h` is a definition with no body, and is not reported as an axiom or as having holes",
            ),
            (
                vec!["u".to_string()],
                "is not reported as an axiom or as having holes",
            ),
            (
                vec!["h".to_string(), "k".to_string()],
                "2 declaration(s) are reported as axioms or as having holes, and 1 definition(s) have no body",
            ),
        ] {
            let mut other = session(antt_terms::StackBudget::UNLIMITED)
                .taking_bodyless(Bodyless::Exactly(reported));
            let e = load_into(&mut other).expect_err("refused");
            assert!(e.message.contains(why), "{}", e.message);
            assert!(
                other.items().is_empty()
                    && (other.globals().trust_report()).is_clean_under::<judged::Decides>()
            );
        }
        // told to take it
        let mut taking = session(antt_terms::StackBudget::UNLIMITED)
            .taking_bodyless(Bodyless::Exactly(vec!["h".to_string()]));
        load_into(&mut taking).expect("loads");
        let got = taking.globals();
        for (x, y) in g
            .defs()
            .from(first)
            .flatten()
            .zip(got.defs().from(first).flatten())
        {
            assert_eq!(
                (&x.name, hashes_of(&g, x), &x.mentions),
                (&y.name, hashes_of(got, y), &y.mentions)
            );
        }
        assert_eq!(
            got.def(got.lookup("h").unwrap()).unwrap().body,
            DefBody::Assumed
        );
        let report = got.trust_report();
        assert_eq!(names(&report.assumed), ["h"]);
        assert_eq!(report.on_trust.len(), if trusted { 3 } else { 0 });
    }
}

/// The loader's two doors agree as the text loader's do: `load_items_trusted` installs what
/// `load_items` installs, unchecked and counted; and both install what the TEXT installed.
#[test]
fn the_binary_form_loads_checked_or_on_trust_alike() {
    use antt_terms::trust::Admission;
    let text = load(TRUSTED).unwrap();
    let bytes = encode_session(&text);
    let mut checked = session(antt_terms::StackBudget::UNLIMITED);
    checked
        .load_items(&bytes, "", &Pool::new(0), Schedule::Fifo)
        .unwrap();
    let mut trusted = session(antt_terms::StackBudget::UNLIMITED);
    trusted
        .load_items_trusted(
            &bytes,
            "",
            antt_terms::trust::TrustedAdmission::granted_by_the_user(),
        )
        .unwrap();
    assert_same_items(&text, &checked, "checked");
    assert_same_items(&text, &trusted, "trusted");
    assert!(checked.globals().admitted_on_trust() == 0);
    assert_eq!(
        trusted.globals().admitted_on_trust(),
        text.items().len(),
        "every loaded item counted as trusted"
    );
    for (i, d) in trusted
        .globals()
        .defs()
        .iter()
        .enumerate()
        .filter_map(|(i, d)| Some((i, d?)))
    {
        let want = if trusted
            .globals()
            .is_prelude(antt_terms::syntax::DefId(i as u32))
        {
            Admission::Checked
        } else {
            Admission::Trusted
        };
        assert_eq!(d.admission, want, "{}", d.name);
    }
    for c in checked.globals().defs().iter().flatten() {
        assert_eq!(c.admission, Admission::Checked, "{}", c.name);
    }
    // and the loaded items WORK: a text checked on top of them computes through them
    let more = "
six : ℕ
six = add four two

pf6 : EqN six (suc (suc (suc (suc (suc (suc zero))))))
pf6 = λ P p. p
";
    checked.load(more).expect("checks against the loaded items");
    trusted
        .load(more)
        .expect("checks against the trusted items");
    // the listing names every item
    let listing = print_listing(&bytes).unwrap();
    for name in [
        "ℕ", "Even", "Pair", "S¹", "Vec", "add", "two", "four", "EqN", "pf", "swap",
    ] {
        assert!(listing.contains(name), "{name} missing from:\n{listing}");
    }
}

/// Sharing inside an item survives the round trip — which the text round trip cannot promise:
/// a definition whose body reuses one node at two occurrences keeps ONE node (and so its body
/// hash) through encode/decode, while printing it and re-reading the text makes two.
#[test]
fn the_binary_form_keeps_sharing_the_text_form_loses() {
    use antt_terms::globals::ItemRef;
    use antt_terms::syntax::{Ix, Tm};
    // f : (A : Type 0) → (A → A → A) → A → A  with body  λ A g x. g (g x x) (g x x),
    // built by hand so that `g x x` is ONE node used twice
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty, body) = {
        let ts = g.terms();
        let ty0 = ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(0))));
        let a2 = ts.add(Tm::Var(Ix(0))); // A under (A)
        let a3 = ts.add(Tm::Var(Ix(1)));
        let a4 = ts.add(Tm::Var(Ix(2)));
        let x_ = ts.name("_");
        let arr = |d: antt_terms::syntax::TmId, c| ts.add(Tm::Pi(x_, d, c));
        // (A → A → A): under A: A is Ix0; inside Pi binders shift
        let gty = arr(a2, arr(a3, a4));
        let a_after_g = ts.add(Tm::Var(Ix(1)));
        let a_after_gx = ts.add(Tm::Var(Ix(2)));
        let ty = ts.add(Tm::Pi(
            ts.name("A"),
            ty0,
            ts.add(Tm::Pi(ts.name("g"), gty, arr(a_after_g, a_after_gx))),
        ));
        // body: λ A g x. g (g x x) (g x x)
        let gv = ts.add(Tm::Var(Ix(1)));
        let xv = ts.add(Tm::Var(Ix(0)));
        let gx = ts.add(Tm::App(gv, xv));
        let gxx = ts.add(Tm::App(gx, xv)); // shared
        let ggxx = ts.add(Tm::App(gv, gxx));
        let inner = ts.add(Tm::App(ggxx, gxx));
        let body = ts.add(Tm::Lam(
            ts.name("A"),
            ts.add(Tm::Lam(ts.name("g"), ts.add(Tm::Lam(ts.name("x"), inner)))),
        ));
        (ty, body)
    };
    let d = g.add_definition("f", &[], ty, body).expect("f checks");
    // (a cache's hash sees sharing)
    let hash = |g: &antt_terms::Globals| {
        let f = g.lookup("f").expect("f");
        let table = crate::digest::Digests::with_bound_names();
        table.of(g).body_hash(f).expect("held")
    };
    let shared_hash = hash(&g);
    // the binary round trip keeps the hash
    let bytes = crate::binary::encode(&g, &[ItemRef::Def(d)], &|_| None).expect("encodable");
    let mut b = session(antt_terms::StackBudget::UNLIMITED);
    b.load_items(&bytes, "", &Pool::new(0), Schedule::Fifo)
        .unwrap();
    let hb = hash(b.globals());
    assert_eq!(hb, shared_hash, "the binary form kept the sharing");
    // the text round trip does not
    let text = crate::session::print_def(&g, d, StackBudget::UNLIMITED)
        .unwrap()
        .expect("printable");
    let t = load(&text).unwrap();
    let ht = hash(t.globals());
    assert_ne!(
        ht, shared_hash,
        "the text form unfolded the shared node (if this fails, the printer now writes sharing — good; delete this half)"
    );
}

/// The audit listing of a binary body (`antt print X.oantt`) suffixes a binder's name where a
/// binder in scope has it already, and a binder called `_` is no exception: in an artifact such
/// a binder can be referred to (a variable is an index), so two of them in scope must not both
/// read `_`. Here `f = λ A _ _. v` with `v` the OUTER of the two: it reads `_`, and the inner
/// binder `_1`. And the name the printer CHOOSES for a term's binder (a header's names, a record
/// type's field labels and `lam*`'s `*` are not chosen: they are printed as they are) is never
/// one of the words the listing prints for a constant, `I i0 i1 F top bot *`, whether or not a
/// suffix is in play (nor a field label of the item: the next test).
#[test]
fn the_listing_renames_a_binder_called_underscore_apart_like_any_other() {
    use antt_terms::globals::ItemRef;
    use antt_terms::syntax::{Ix, Tm};
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty, body) = {
        let ts = g.terms();
        let ty0 = ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(0))));
        let anon = ts.name("_");
        // (A : Type 0) → A → A → A
        let a_under = |k: u32| ts.add(Tm::Var(Ix(k)));
        let ty = ts.add(Tm::Pi(
            ts.name("A"),
            ty0,
            ts.add(Tm::Pi(
                anon,
                a_under(0),
                ts.add(Tm::Pi(anon, a_under(1), a_under(2))),
            )),
        ));
        // λ A _ _. (the outer `_`: index 1)
        let body = ts.add(Tm::Lam(
            ts.name("A"),
            ts.add(Tm::Lam(anon, ts.add(Tm::Lam(anon, ts.add(Tm::Var(Ix(1))))))),
        ));
        (ty, body)
    };
    let d = g.add_definition("f", &[], ty, body).expect("f checks");
    let bytes = crate::binary::encode(&g, &[ItemRef::Def(d)], &|_| None).expect("encodable");
    let listing = print_listing(&bytes).unwrap();
    assert!(
        listing.contains("(lam A (lam _ (lam _1 _)))"),
        "the body reads otherwise:\n{listing}"
    );
    // (its type: each arrow's binder is in scope of the next)
    assert!(
        listing.contains("(Pi A (Type 0) (Pi _ A (Pi _1 A A)))"),
        "the type reads otherwise:\n{listing}"
    );
    // the name chosen for a term's binder never spells one of the listing's own atoms: an inner
    // `i` under an outer `i` is `i2`, since `i1` is the interval's endpoint; a binder the file
    // calls `F` is `F1`
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty, body) = {
        let ts = g.terms();
        let ty0 = ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(0))));
        let (i, f) = (ts.name("i"), ts.name("F"));
        let var = |k: u32| ts.add(Tm::Var(Ix(k)));
        // (F : Type 0) → F → F → F, and λ F i i. (the inner `i`)
        let ty = ts.add(Tm::Pi(
            f,
            ty0,
            ts.add(Tm::Pi(i, var(0), ts.add(Tm::Pi(i, var(1), var(2))))),
        ));
        let body = ts.add(Tm::Lam(f, ts.add(Tm::Lam(i, ts.add(Tm::Lam(i, var(0)))))));
        (ty, body)
    };
    let d = g.add_definition("k", &[], ty, body).expect("k checks");
    let bytes = crate::binary::encode(&g, &[ItemRef::Def(d)], &|_| None).expect("encodable");
    let listing = print_listing(&bytes).unwrap();
    assert!(
        listing.contains("(lam F1 (lam i (lam i2 i2)))"),
        "the body reads otherwise:\n{listing}"
    );
}

/// A term's text is written once, however deep its forms nest: one buffer serves the whole term.
/// Made from its children's texts at each node, the text of this numeral, a nest of 100,000
/// constructors, would be copied at every level: 8.2 s where this takes 0.9 s, most of it the load. No
/// time is asserted, so a printer that copies would pass too: what is pinned is the text, and that a nest
/// this deep is listed at all. Under `n` BINDERS each binder and variable still looks through the
/// `n` names in scope.
#[test]
fn a_deep_nest_is_listed() {
    let depth = 100_000;
    // (the reader, the kernel and the printer all recurse as deep as the term; the pages of a
    // thread's stack are taken up only as they are touched)
    let listing = std::thread::Builder::new()
        .stack_size(4 << 30)
        .spawn(move || {
            let src = format!(
                "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\nn : ℕ\nn = {}zero{}\n",
                "suc (".repeat(depth),
                ")".repeat(depth)
            );
            print_listing(&encode_session(&load(&src).unwrap())).unwrap()
        })
        .unwrap()
        .join()
        .unwrap();
    let body = listing
        .lines()
        .find_map(|l| l.strip_prefix("n = "))
        .expect("n is listed");
    assert_eq!(
        body,
        format!(
            "{}(con ℕ.zero){}",
            "(con ℕ.suc ".repeat(depth),
            ")".repeat(depth)
        )
    );
}

/// The audit listing can be read with no type checker: a bare name in it means the NEAREST binder
/// of that spelling. A record type's field label is printed as the file has it and binds in the
/// fields after it, so (1) no binder the printer names takes a label's spelling: `λ x. {x : Type 0;
/// y : x}` whose last `x` is the λ's reads `(lam x1 (Sg (x …) (y x1)))`; and (2) where renaming
/// cannot help, a label under a label of the same spelling or under a header's name, the variable
/// says how many nearer names of its spelling to pass over: `x@1`. No name is written with a bare
/// `@` in it, so the mark cannot be a name. The definitions' listings are then read back by
/// nearest name and give the indices the terms were built with. And a variable spelled like one
/// of the seven constant words always carries the mark, `F@0`, as does one that is applied; a
/// reference to a definition has the head `def`.
#[test]
fn the_listing_reads_rightly_by_nearest_binder_under_a_label_of_a_binders_spelling() {
    use antt_terms::globals::ItemRef;
    use antt_terms::syntax::{Ix, Tm};
    // the de Bruijn index of every variable of a listed term, left to right, read with no type
    // checker: `lam`, `Pi` and each `Sg` field bind; a bare word is the nearest binder of its
    // spelling, `x@k` the one `k` further out (a word in double quotes is a name, `@` and all)
    fn indices(text: &str) -> Vec<usize> {
        fn go(toks: &[String], at: &mut usize, env: &mut Vec<String>, out: &mut Vec<usize>) {
            let t = toks[*at].clone();
            *at += 1;
            if t != "(" {
                let unquoted = |s: &str| s.trim_matches('"').to_string();
                let (name, skip) = match t.rsplit_once('@') {
                    Some((n, k)) if !t.ends_with('"') => {
                        (unquoted(n), k.parse::<usize>().expect("a number"))
                    }
                    _ => (unquoted(&t), 0),
                };
                let found = env
                    .iter()
                    .rev()
                    .enumerate()
                    .filter(|(_, n)| **n == name)
                    .nth(skip)
                    .unwrap_or_else(|| panic!("{name} (skip {skip}) is not in scope: {env:?}"));
                out.push(found.0);
                return;
            }
            let head = toks[*at].clone();
            let depth = env.len();
            match head.as_str() {
                "lam" => {
                    *at += 1;
                    env.push(toks[*at].trim_matches('"').to_string());
                    *at += 1;
                    go(toks, at, env, out);
                }
                "Pi" => {
                    *at += 1;
                    let x = toks[*at].trim_matches('"').to_string();
                    *at += 1;
                    go(toks, at, env, out);
                    env.push(x);
                    go(toks, at, env, out);
                }
                "Sg" => {
                    *at += 1;
                    while toks[*at] == "(" {
                        let label = toks[*at + 1].trim_matches('"').to_string();
                        *at += 2;
                        go(toks, at, env, out);
                        assert_eq!(toks[*at], ")");
                        *at += 1;
                        env.push(label);
                    }
                }
                "Type" => *at += 2,
                _ => {
                    while toks[*at] != ")" {
                        go(toks, at, env, out);
                    }
                }
            }
            env.truncate(depth);
            assert_eq!(toks[*at], ")", "in {toks:?}");
            *at += 1;
        }
        let toks: Vec<String> = text
            .replace('(', " ( ")
            .replace(')', " ) ")
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let (mut at, mut env, mut out) = (0, Vec::new(), Vec::new());
        go(&toks, &mut at, &mut env, &mut out);
        assert_eq!(at, toks.len(), "trailing text in {text}");
        out
    }
    let body_of = |listing: &str, name: &str| -> String {
        let line = listing
            .lines()
            .find(|l| l.starts_with(&format!("{name} = ")))
            .unwrap_or_else(|| panic!("no body of {name}:\n{listing}"));
        line[name.len() + 3..].to_string()
    };
    let listing_of = |g: &antt_terms::Globals, d| {
        let bytes = crate::binary::encode(g, &[ItemRef::Def(d)], &|_| None).expect("encodable");
        print_listing(&bytes).unwrap()
    };
    // (1) a binder against a label: K = λ x. {x : Type 0; y : x} with the last x the λ's
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty, body) = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        let (x, y) = (ts.name("x"), ts.name("y"));
        let ty = ts.add(Tm::Pi(x, level(0), level(1)));
        let fields = ts.fields(&[(x, level(0)), (y, ts.add(Tm::Var(Ix(1))))]);
        let body = ts.add(Tm::Lam(x, ts.add(Tm::RecTy(fields))));
        (ty, body)
    };
    let d = g.add_definition("K", &[], ty, body).expect("K checks");
    let listing = listing_of(&g, d);
    let k = body_of(&listing, "K");
    assert_eq!(k, "(lam x1 (Sg (x (Type 0)) (y x1)))", "{listing}");
    assert_eq!(indices(&k), [1], "{k}");
    // (the suffix passes over a label too: with labels x and x1 under it the λ's x reads x2)
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty, body) = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        let (x, x1) = (ts.name("x"), ts.name("x1"));
        let ty = ts.add(Tm::Pi(x, level(0), level(1)));
        let fields = ts.fields(&[(x, level(0)), (x1, ts.add(Tm::Var(Ix(1))))]);
        let body = ts.add(Tm::Lam(x, ts.add(Tm::RecTy(fields))));
        (ty, body)
    };
    let d = g.add_definition("K", &[], ty, body).expect("K checks");
    let k = body_of(&listing_of(&g, d), "K");
    assert_eq!(k, "(lam x2 (Sg (x (Type 0)) (x1 x2)))");
    assert_eq!(indices(&k), [1], "{k}");
    // (2) a label against a label: R = {x : Type 0; y : {x : Type 0; z : x}} with the last x the
    // OUTER label; no name can be changed, so the variable carries the skip count
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty, body) = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        let (x, y, z) = (ts.name("x"), ts.name("y"), ts.name("z"));
        let inner = ts.fields(&[(x, level(0)), (z, ts.add(Tm::Var(Ix(1))))]);
        let outer = ts.fields(&[(x, level(0)), (y, ts.add(Tm::RecTy(inner)))]);
        (level(1), ts.add(Tm::RecTy(outer)))
    };
    let d = g.add_definition("R", &[], ty, body).expect("R checks");
    let listing = listing_of(&g, d);
    let r = body_of(&listing, "R");
    assert_eq!(
        r, "(Sg (x (Type 0)) (y (Sg (x (Type 0)) (z x@1))))",
        "{listing}"
    );
    assert_eq!(indices(&r), [1], "{r}");
    // the same record type with the last x the INNER label needs no mark
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty, body) = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        let (x, y, z) = (ts.name("x"), ts.name("y"), ts.name("z"));
        let inner = ts.fields(&[(x, level(0)), (z, ts.add(Tm::Var(Ix(0))))]);
        let outer = ts.fields(&[(x, level(0)), (y, ts.add(Tm::RecTy(inner)))]);
        (level(1), ts.add(Tm::RecTy(outer)))
    };
    let d = g.add_definition("R", &[], ty, body).expect("R checks");
    let r = body_of(&listing_of(&g, d), "R");
    assert_eq!(r, "(Sg (x (Type 0)) (y (Sg (x (Type 0)) (z x))))");
    assert_eq!(indices(&r), [0], "{r}");
    // (a name that holds `@`, which only the kernel's API or a quoted name of the core text
    // format can make, is written in double quotes wherever it stands: λ x@1. {x@1 : Type 0;
    // y : x@1}, the last one the λ's: the binder moves off the label and nothing reads as a mark)
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty, body) = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        let (x, y) = (ts.name("x@1"), ts.name("y"));
        let ty = ts.add(Tm::Pi(x, level(0), level(1)));
        let fields = ts.fields(&[(x, level(0)), (y, ts.add(Tm::Var(Ix(1))))]);
        let body = ts.add(Tm::Lam(x, ts.add(Tm::RecTy(fields))));
        (ty, body)
    };
    let d = g.add_definition("K", &[], ty, body).expect("K checks");
    let k = body_of(&listing_of(&g, d), "K");
    assert_eq!(k, "(lam \"x@11\" (Sg (\"x@1\" (Type 0)) (y \"x@11\")))");
    assert_eq!(indices(&k), [1], "{k}");
    // (a binder may spell a global name of the file: a reference to a definition has a head of its
    // own; here k = λ g. g-the-definition)
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (gd, kd) = {
        let (ty1, ty0, kty, kbody_of);
        {
            let ts = g.terms();
            let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
            ty1 = level(1);
            ty0 = level(0);
            kty = ts.add(Tm::Pi(ts.name("g"), level(0), level(1)));
            kbody_of = |ts: &antt_terms::syntax::Terms, d| {
                let ls = ts.level_args(&[]);
                ts.add(Tm::Lam(ts.name("g"), ts.add(Tm::Def(d, ls))))
            };
        }
        let gd = g.add_definition("g", &[], ty1, ty0).expect("g checks");
        let kbody = kbody_of(g.terms(), gd);
        let kd = g.add_definition("k", &[], kty, kbody).expect("k checks");
        (gd, kd)
    };
    let bytes = crate::binary::encode(&g, &[ItemRef::Def(gd), ItemRef::Def(kd)], &|_| None)
        .expect("encodable");
    let listing = print_listing(&bytes).unwrap();
    assert_eq!(body_of(&listing, "k"), "(lam g (def g))", "{listing}");
    // (3) a header's name against a label: record H (x : Type 0) where f : {x : Type 0; y : x}
    // with the last x the PARAMETER; a header's names are printed as the file has them too
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let sig = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        let (x, y) = (ts.name("x"), ts.name("y"));
        let fields = ts.fields(&[(x, level(0)), (y, ts.add(Tm::Var(Ix(1))))]);
        antt_terms::record::RecordSig {
            name: "H".into(),
            level_names: vec![],
            level: antt_terms::level::Level::constant(1),
            params: vec![("x".into(), level(0))],
            fields: vec![("f".into(), ts.add(Tm::RecTy(fields)))],
        }
    };
    let h = g.add_record(&sig).expect("H checks");
    let bytes = crate::binary::encode(&g, &[ItemRef::Record(h)], &|_| None).expect("encodable");
    let listing = print_listing(&bytes).unwrap();
    assert!(
        listing.contains("(Sg (x (Type 0)) (y x@1))"),
        "the field's type reads otherwise:\n{listing}"
    );
    // (4) a variable that spells one of the listing's seven constant words carries its mark even
    // when nothing hides it, so that a bare one of them in a term is the constant: record G
    // (F : Type 0) where f : F, the F of f's type the parameter
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let sig = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        antt_terms::record::RecordSig {
            name: "G".into(),
            level_names: vec![],
            level: antt_terms::level::Level::constant(0),
            params: vec![("F".into(), level(0))],
            fields: vec![("f".into(), ts.add(Tm::Var(Ix(0))))],
        }
    };
    let r = g.add_record(&sig).expect("G checks");
    let bytes = crate::binary::encode(&g, &[ItemRef::Record(r)], &|_| None).expect("encodable");
    let listing = print_listing(&bytes).unwrap();
    assert!(
        listing.contains("f : F@0"),
        "the field's type reads otherwise:\n{listing}"
    );
    // (5) where a term stands, an unmarked word after `(` is a head, whatever the file's items are
    // called and whatever is in scope: a reference to a definition has a head of its own, also
    // one named like a head, and a variable that is applied carries its mark
    let listed = |src: &str| print_listing(&encode_session(&load(src).unwrap())).unwrap();
    let listing = listed(
        "Sg : Type 1\nSg = Type 0\nand {α} : Type (α + 1)\nand = Type α\nk : Type 1\nk = Sg\nj : Type 3\nj = and {2}\n",
    );
    assert_eq!(body_of(&listing, "k"), "(def Sg)", "{listing}");
    assert_eq!(body_of(&listing, "j"), "(def and 2)", "{listing}");
    let listing = listed(
        "ap : (Type 0 → Type 0 → Type 0) → Type 0 → Type 0\nap = λ rec x. rec x x\nR : Type 1\nR = {sys : Type 0 → Type 0; y : (A : Type 0) → sys A}\n",
    );
    assert_eq!(
        body_of(&listing, "ap"),
        "(lam rec (lam x ((rec@0 x) x)))",
        "{listing}"
    );
    assert_eq!(
        body_of(&listing, "R"),
        "(Sg (sys (Pi _ (Type 0) (Type 0))) (y (Pi A (Type 0) (sys@0 A))))",
        "{listing}"
    );
    // … and under a header's name spelled like a definition of the file: record H (p : Type 0)
    // where f : p-the-definition
    let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
    let (ty1, ty0) = {
        let ts = g.terms();
        let level = |n| ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(n))));
        (level(1), level(0))
    };
    let p = g.add_definition("p", &[], ty1, ty0).expect("p checks");
    let sig = {
        let ts = g.terms();
        antt_terms::record::RecordSig {
            name: "H".into(),
            level_names: vec![],
            level: antt_terms::level::Level::constant(1),
            params: vec![("p".into(), ty0)],
            fields: vec![("f".into(), ts.add(Tm::Def(p, ts.level_args(&[]))))],
        }
    };
    let h = g.add_record(&sig).expect("H checks");
    let items = [ItemRef::Def(p), ItemRef::Record(h)];
    let bytes = crate::binary::encode(&g, &items, &|_| None).expect("encodable");
    let listing = print_listing(&bytes).unwrap();
    assert!(listing.contains("  f : (def p)\n"), "{listing}");
    // (6) in a data constructor's line the sort's parameters are the variables they are: one
    // spelled like a constant word carries its mark in the target and in a recursive field's type
    let listing = listed("data D (I : Type 0) : Type 0 where\n  c : (v : I) → (r : D I) → D I\n");
    assert!(
        listing.contains("  c : (v : I@0) → (r : D I@0) → D I@0\n"),
        "{listing}"
    );
    // (hidden by a field or a domain's name of its spelling,
    // a parameter says how many to pass over)
    use crate::binary::Bound;
    let env = ["p", "q", "p", "p"].map(|n| Bound::Name(n.into()));
    assert_eq!(crate::binary::pnames(2, &env), " p@2 q");
    // (nearer names are counted however they are written: a label `7` hides a parameter `"7"`)
    let env = [Bound::Name("7".into()), Bound::Label("7".into())];
    assert_eq!(crate::binary::pnames(2, &env), " \"7\"@1 7");
    // … and a sort is a name bound outside the whole line. A bare word is the nearest name of its
    // spelling, here the field; the sort past it has the mark, and so has one that spells a constant
    let listing = listed(
        "data D : Type 1 | E : (A : Type 0) → A → Type 1 where\n  c : (D : Type 0) → (x : D) → E D x\n  d : (D : Type 0) → D@1\n",
    );
    assert!(
        listing.contains("  c : (D : (Type 0)) → (x : D) → E D x\n  d : (D : (Type 0)) → D@1\n"),
        "{listing}"
    );
    let listing = listed("data F : Type 0 where\n  c : (r : F) → F\n");
    assert!(listing.contains("  c : (r : F@0) → F@0\n"), "{listing}");
    // what the sort's mark counts: no recursive field and no dimension; a domain's binders; the
    // parameters, outside which the sort is bound
    for (text, line) in [
        (
            "data D : Type 0 where\n  c : (D : D) → (D : 𝕀) → D@2\n",
            "  c : (D : D) → (D : 𝕀) → D\n",
        ),
        (
            "data D : Type 1 where\n  c : (y : (D : Type 0) → D@1) → D\n",
            "  c : (y : ((D : (Type 0)) → D@1)) → D\n",
        ),
        (
            "data D (D : Type 0) : Type 0 where\n  c : (D : D) → D@2 D@1\n",
            "  c : (D : D) → D@2 D@1\n",
        ),
    ] {
        let listing = listed(text);
        assert!(listing.contains(line), "{listing}");
    }
    // (7) `@` begins a mark and nothing else: the extension application's head is `eapp`; and no
    // dimension that the printer names is spelled `sys`, the head of the system under it
    let listing = listed(
        "use : (A : Type 0) → (a : A) → (Ext (sys. A) [sys = 0 ↦ a]) → 𝕀 → A\nuse = λ A a e (k : 𝕀). e @ k\n",
    );
    assert!(
        body_of(&listing, "use").ends_with("(eapp e k)))))"),
        "{listing}"
    );
    assert!(
        listing.contains("(Ext sys1 (A (sys ((= sys1 i0) a))))"),
        "{listing}"
    );
}

/// What is wrong with a REAL body is an error naming the byte, before anything is admitted: cut
/// short at many points, a trailing byte, a wrong magic — each leaves the session holding exactly
/// what it held, and a text loads on top of it afterward; and a byte flipped anywhere in it never panics
/// the loader (it is refused, or — when the flip happens to give another well-formed body —
/// loaded and judged by the kernel). The hand-made cases are the next test.
#[test]
fn a_damaged_binary_form_admits_nothing() {
    let text = load(TRUSTED).unwrap();
    let bytes = encode_session(&text);
    let refuses = |bad: &[u8], what: &str| {
        let mut s = session(antt_terms::StackBudget::UNLIMITED);
        let installed = |s: &Session| s.globals().item_refs().collect::<Vec<_>>();
        let before = installed(&s);
        let e = s
            .load_items(bad, "", &Pool::new(0), Schedule::Fifo)
            .err()
            .unwrap_or_else(|| panic!("{what}: loaded"));
        assert_eq!(e.kind, FrontErrorKind::Parse, "{what}: {e}");
        assert!(e.message.contains("at byte"), "{what}: {e}");
        assert_eq!(installed(&s), before, "{what}: something was admitted");
        assert!(s.items().is_empty(), "{what}");
        // the session is usable: nothing is left prepared, and the arena's segment is closed
        s.load(TRUSTED)
            .unwrap_or_else(|e| panic!("{what}: the session is unusable afterward: {e}"));
    };
    // cut short at many points (every 1/17th of the body, and the last byte)
    for k in 1..17 {
        let at = bytes.len() * k / 17;
        refuses(&bytes[..at], &format!("cut at {at}"));
    }
    refuses(&bytes[..bytes.len() - 1], "cut by one byte");
    // trailing bytes
    let mut longer = bytes.clone();
    longer.push(0);
    refuses(&longer, "a trailing byte");
    // bad magic
    let mut bad = bytes.clone();
    bad[0] ^= 1;
    refuses(&bad, "bad magic");
    // every single-byte flip in the body either refuses cleanly or (rarely: a flip that yields
    // another well-formed body) loads SOMETHING the kernel then judges — never a panic
    for at in (4..bytes.len()).step_by(bytes.len() / 97 + 1) {
        let mut bad = bytes.clone();
        bad[at] ^= 0x40;
        let mut s = session(antt_terms::StackBudget::UNLIMITED);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            s.load_items(&bad, "", &Pool::new(0), Schedule::Fifo)
        }));
        assert!(r.is_ok(), "a flipped byte at {at} panicked the loader");
    }
}

/// A body that decodes whole, and of which the kernel refuses a LATER item, admits nothing, checked
/// or on trust. The error names the item refused, the session holds what it held, and none of the
/// body's names is taken. The same body with the fault mended then loads whole, in the same
/// session, by the same road. The body's first item has no body, so that it would show in the trust
/// report if it were left behind.
#[test]
fn a_body_of_which_a_later_item_is_refused_admits_nothing() {
    use crate::binary::Bodyless;
    use antt_terms::globals::ItemRef;
    use antt_terms::syntax::{DataId, Tm};
    let grant = antt_terms::trust::TrustedAdmission::granted_by_the_user;
    // `h : Type 0` with no body, `data D = c`, `third`, `last : D = c`. The sender takes them on
    // trust, so `third` may be what no check admits.
    let body = |third: &str| {
        let mut g = judged(antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED));
        let type0 = {
            let ts = g.terms();
            ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(0))))
        };
        let h = g.add_assumed_definition("h", &[], type0).expect("h");
        let mut sender = Session::on_globals(g);
        let text = format!("data D : Type 0 where\n  c : D\n\n{third}\nlast : D\nlast = c\n");
        sender.load_trusted(&text, grant()).expect("on trust");
        let items: Vec<ItemRef> = std::iter::once(ItemRef::Def(h))
            .chain(item_refs(&sender))
            .collect();
        crate::binary::encode(sender.globals(), &items, &|x| sender.data_sig(x).cloned())
            .expect("encodable")
    };
    const NAMES: [&str; 5] = ["h", "D", "c", "bad", "last"];
    let mended = body("bad : Type 1\nbad = Type 0\n");
    let ill_typed = (
        "bad",
        body("bad : Type 0\nbad = Type 0\n"),
        ErrorKind::TypeMismatch,
    );
    // (the receiving session has a `taken` of its own)
    let taken = (
        "taken",
        body("taken : Type 1\ntaken = Type 0\n"),
        ErrorKind::DuplicateDefinition,
    );
    for (trusted, (refused, faulty, kind)) in [(false, &ill_typed), (false, &taken), (true, &taken)]
    {
        let what = format!("`{refused}` is to be refused, on trust: {trusted}");
        let load_into = |s: &mut Session, bytes: &[u8]| match trusted {
            false => s.load_items(bytes, "", &Pool::new(0), Schedule::Fifo),
            true => s.load_items_trusted(bytes, "", grant()),
        };
        let mut s = session(antt_terms::StackBudget::UNLIMITED)
            .taking_bodyless(Bodyless::Exactly(vec!["h".to_string()]));
        s.load("taken : Type 1\ntaken = Type 0\n").expect("taken");
        let held = |s: &Session| {
            let g = s.globals();
            (
                s.items().to_vec(),
                g.item_refs().collect::<Vec<_>>(),
                g.trust_report(),
            )
        };
        let (before, d) = (held(&s), s.globals().next_data_id());
        let e = load_into(&mut s, faulty).expect_err(&what);
        assert_eq!(e.kind, FrontErrorKind::Kernel(*kind), "{what}: {e}");
        assert_eq!(e.definition.as_deref(), Some(*refused), "{what}: {e}");
        assert_eq!(held(&s), before, "{what}: something was admitted");
        for name in NAMES {
            assert!(!s.globals().name_taken(name), "{what}: {name} is taken");
        }
        assert!(
            s.data_sig(d).is_none() && s.globals().data(d).is_none(),
            "{what}: something is kept of the body's D"
        );
        load_into(&mut s, &mended)
            .unwrap_or_else(|e| panic!("{what}: then the mended body is refused: {e}"));
        assert_eq!(s.items().len(), before.0.len() + 4, "{what}");
        for name in NAMES {
            assert!(s.globals().name_taken(name), "{what}: no {name}");
        }
        // (`D` has an id of its own: the one that the refused body's had is spent)
        let again = DataId(d.0 + 1);
        assert!(
            s.data_sig(again).is_some() && s.globals().data(again).is_some(),
            "{what}"
        );
        assert!(s.globals().data(d).is_none(), "{what}");
        let report = s.globals().trust_report();
        assert_eq!(
            report.assumed.iter().map(|n| &**n).collect::<Vec<_>>(),
            ["h"],
            "{what}"
        );
        assert_eq!(report.on_trust.len(), if trusted { 4 } else { 0 }, "{what}");
    }
}

/// Whichever single bit of an encoding is flipped, the writer's read-back refuses the bytes unless
/// they still load as the same items by every hash the kernel keeps. The two declarations added
/// have two parameters of one type, whose type nodes a flipped index can merge.
#[test]
fn read_back_passes_only_bytes_that_load_as_the_items_encoded() {
    let src = format!(
        "{TRUSTED}
record Two (A : Type 0) (B : Type 0) : Type 0 where
  fst : A
  snd : B

data D (A : Type 0) (B : Type 0) : Type 0 where
  mk : A → B → D A B
"
    );
    let first = load(&src).unwrap();
    let bytes = encode_session(&first);
    let arena = first.globals().terms().final_lengths();
    let mut passed = 0;
    for at in 4..bytes.len() {
        for bit in 0..8 {
            let mut changed = bytes.clone();
            changed[at] ^= 1 << bit;
            let read = read_back_in(&first, &changed);
            assert_eq!(
                first.globals().terms().final_lengths(),
                arena,
                "byte {at}, bit {bit}"
            );
            if read.is_ok() {
                passed += 1;
                let what = format!("byte {at}, bit {bit}");
                let mut s = session(antt_terms::StackBudget::UNLIMITED);
                s.load_items(&changed, "", &Pool::new(0), Schedule::Fifo)
                    .unwrap_or_else(|e| panic!("{what} read back but does not load: {e}"));
                assert_same_items(&first, &s, &what);
            }
        }
    }
    assert!(passed < bytes.len(), "{passed} changes read back");
    // a binder's name is part of the item read back, though no kernel hash covers it
    let at = bytes.windows(3).position(|w| w == b"\x02ih").unwrap();
    let mut renamed = bytes.clone();
    renamed[at + 1] = b'j';
    read_back_in(&first, &renamed).expect_err("a renamed binder read back");
    // a name that resolves only because the writer's session holds the item itself
    let g = first.globals();
    let item = |n: &str| antt_terms::globals::ItemRef::Def(g.lookup(n).unwrap());
    let four = crate::binary::encode(g, &[item("four")], &|_| None).unwrap();
    let e = crate::binary::read_back(
        &four,
        g,
        &[item("add"), item("two"), item("four")],
        &|_| None,
        "",
    )
    .expect_err("`four` names `add` and `two`, which are in the list");
    assert!(e.0.contains("by position"), "{e}");
}

/// Kept node lists change no byte and no verdict: each item encoded alone, then all of them (as
/// a module's groups are encoded before its file), give the same bytes, and each bit flipped
/// after the first four bytes gets the same read-back answer as without kept lists.
#[test]
fn kept_lists_of_nodes_change_no_byte_and_no_verdict() {
    use crate::binary::{NodeLists, Source, encode_with, read_back_with};
    let first = load(TRUSTED).unwrap();
    let (g, items) = (Source::of(first.globals()), item_refs(&first));
    let sig = |x| first.data_sig(x).cloned();
    let (bytes, kept) = (encode_session(&first), NodeLists::default());
    for item in &items {
        let alone = encode_with(&kept, g, &[*item], &sig).expect("encodable");
        let afresh = crate::binary::encode(first.globals(), &[*item], &sig);
        assert_eq!(alone, afresh.unwrap());
    }
    assert_eq!(encode_with(&kept, g, &items, &sig).unwrap(), bytes);
    for at in 4..bytes.len() {
        for bit in 0..8 {
            let mut changed = bytes.clone();
            changed[at] ^= 1 << bit;
            let with = read_back_with(&kept, &changed, g, &items, &sig, "");
            let with = with.map(|_| ()).map_err(|e| e.0);
            let without = read_back_in(&first, &changed).map_err(|e| e.0);
            assert_eq!(with, without, "byte {at}, bit {bit}");
        }
    }
    read_back_with(&kept, &bytes, g, &items, &sig, "").expect("reads back");
}

#[test]
fn a_constructor_is_found_in_its_own_sort_alone() {
    let text = format!("{TRUSTED}\none : Odd\none = osuc ezero\n");
    let session = load(&text).unwrap();
    let g = session.globals();
    let one = [antt_terms::globals::ItemRef::Def(g.lookup("one").unwrap())];
    let mut bytes = crate::binary::encode(g, &one, &|_| None).expect("encodable");
    let at = bytes.windows(4).position(|w| w == b"\x03Odd").unwrap();
    bytes.splice(at..at + 4, *b"\x04Even");
    let refused = crate::binary::read_back(&bytes, g, &one, &|_| None, "").unwrap_err();
    let words = "data type `Even` has no constructor `osuc`";
    assert!(refused.0.contains(words), "{refused}");
}

/// Each item by itself names the others by their names, which another thread looks up through a hand on the session.
#[test]
fn another_thread_writes_and_reads_back_as_the_sessions_own_does() {
    use crate::binary::{Source, encode_with, read_back_with};
    let first = load(TRUSTED).unwrap();
    let (g, items) = (first.globals(), item_refs(&first));
    let datas = (0..g.datas().len() as u32).map(antt_terms::syntax::DataId);
    let sigs = Vec::from_iter(datas.map(|x| first.data_sig(x).cloned()));
    let said = |source: Source<'_>| {
        let (sig, lists) = (
            |x: antt_terms::syntax::DataId| sigs[x.0 as usize].clone(),
            Default::default(),
        );
        let mut said = Vec::new();
        for these in items.chunks(1).chain([&items[..]]) {
            let bytes = encode_with(&lists, source, these, &sig).expect("encodable");
            read_back_with(&lists, &bytes, source, these, &sig, "").expect("reads back");
            for at in 0..bytes.len() * 8 {
                let mut changed = bytes.clone();
                changed[at / 8] ^= 1 << (at % 8);
                let read = read_back_with(&lists, &changed, source, these, &sig, "");
                said.push(read.map_err(|e| e.0.into_bytes()).err());
            }
            said.push(Some(bytes));
        }
        said
    };
    let here = said(Source::of(g));
    let (hand, said) = (first.into_globals().hand(), &said);
    let there = move || said(Source::of(&hand));
    assert!(here == std::thread::scope(|threads| threads.spawn(there).join().unwrap()));
}

/// A module's binary form is decoded into kernel terms with no parser in front, so bytes can hold
/// a path constructor's face that no text spells: one that shares its subterms level by level, or
/// one nested deeper than the stack. The kernel reads a face by recursion when the item is
/// prepared. Loading such bytes ends in the kernel's refusal.
#[test]
fn bytes_holding_a_face_too_large_or_too_deep_to_read_are_refused() {
    use antt_terms::Globals;
    use antt_terms::data::{ConSig, DataSig, FieldSig, SortSig};
    use antt_terms::globals::ItemRef;
    use antt_terms::store::Limits;
    use antt_terms::syntax::{ConRef, DataId, Ix, Tm, TmId};
    // data X : Type 0 where leaf : X; node : X → X → X; p : (i : 𝕀) → X [i = 0 ↦ face]
    fn sig(g: &Globals, face: TmId) -> DataSig {
        let ts = g.terms();
        let con = |name: &str, fields: &[&str]| ConSig {
            name: name.into(),
            fields: (fields.iter())
                .map(|f| FieldSig::Rec {
                    name: (*f).into(),
                    doms: vec![],
                    sort: 0,
                    indices: vec![],
                })
                .collect(),
            sort: 0,
            target_indices: vec![],
            dims: vec![],
            boundary: vec![],
        };
        let mut p = con("p", &[]);
        p.dims = vec!["i".into()];
        let at_zero = ts.add(Tm::CofEq(ts.add(Tm::Var(Ix(0))), ts.add(Tm::I0)));
        p.boundary = vec![(at_zero, face)];
        DataSig {
            level_names: vec![],
            level: antt_terms::level::Level::constant(0),
            params: vec![],
            sorts: vec![SortSig {
                name: "X".into(),
                indices: vec![],
            }],
            cons: vec![con("leaf", &[]), con("node", &["l", "r"]), p],
        }
    }
    // the declaration admitted with the face `leaf`, written out with `levels` of `node l m` in
    // its place, `l` being `m` itself when the levels share
    fn forged(levels: usize, share: bool) -> Vec<u8> {
        let mut g = judged(Globals::on(antt_terms::StackBudget::UNLIMITED));
        let apply = |g: &Globals, data: DataId, con, args: &[TmId]| {
            (g.terms()).add(Tm::Con(ConRef { data, con }, g.terms().args(args)))
        };
        let leaf = apply(&g, g.next_data_id(), 0, &[]);
        let honest = sig(&g, leaf);
        let x = g.add_data(&honest).expect("admitted");
        let leaf = apply(&g, x, 0, &[]);
        let face = (0..levels).fold(leaf, |m, _| {
            apply(&g, x, 1, &[if share { m } else { leaf }, m])
        });
        let other = sig(&g, face);
        crate::binary::encode(&g, &[ItemRef::Data(x)], &|_| Some(other.clone())).expect("encodable")
    }
    const STACK: usize = 8 << 20;
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            let limits = Limits::on(StackBudget::at_thread_entry(STACK));
            // (26 levels first: uncounted they take seconds and fail here, where 70 never return)
            let cases = [
                (
                    forged(26, true),
                    limits.with_max_steps(100_000),
                    "takes more than the step limit",
                ),
                (
                    forged(70, true),
                    limits.with_max_steps(100_000),
                    "takes more than the step limit",
                ),
                (forged(300_000, false), limits, "nested deeper"),
            ];
            for (bytes, limits, says) in cases {
                let mut s = opened(Globals::with_limits(limits));
                let e = s
                    .load_items(&bytes, "", &Pool::new(0), Schedule::Fifo)
                    .expect_err("refused");
                assert_eq!(
                    e.kind,
                    FrontErrorKind::Kernel(ErrorKind::ResourceLimit),
                    "{e}"
                );
                assert!(e.message.contains(says), "{e}");
            }
        })
        .expect("a thread")
        .join()
        .expect("refused without overflowing");
}

/// An item admitted on trust gets one kernel pass, the scope pass, which recurses on the term's
/// nesting. Bytes can nest a term deeper than the stack where preparation reads it by work lists
/// and so never notices: here in an external subterm of a face. Loaded on trust they are refused
/// as they are when checked.
#[test]
fn bytes_nested_deeper_than_the_stack_are_refused_on_trust_too() {
    use antt_terms::Globals;
    use antt_terms::data::{ConSig, DataSig, FieldSig, SortSig};
    use antt_terms::globals::ItemRef;
    use antt_terms::level::Level;
    use antt_terms::store::Limits;
    use antt_terms::syntax::{ConRef, DataId, Ix, Tm, TmId};
    use antt_terms::trust::TrustedAdmission;
    // data X : Type 1 where leaf : X; tag : Type 0 → X → X; p : (i : 𝕀) → X [i = 0 ↦ face]
    fn sig(g: &Globals, face: TmId) -> DataSig {
        let ts = g.terms();
        let con = |name: &str, fields: Vec<FieldSig>| ConSig {
            name: name.into(),
            fields,
            sort: 0,
            target_indices: vec![],
            dims: vec![],
            boundary: vec![],
        };
        let tagged = FieldSig::Ext {
            name: "a".into(),
            ty: ts.add(Tm::Type(ts.level(Level::constant(0)))),
        };
        let rest = FieldSig::Rec {
            name: "x".into(),
            doms: vec![],
            sort: 0,
            indices: vec![],
        };
        let mut p = con("p", vec![]);
        p.dims = vec!["i".into()];
        let at_zero = ts.add(Tm::CofEq(ts.add(Tm::Var(Ix(0))), ts.add(Tm::I0)));
        p.boundary = vec![(at_zero, face)];
        DataSig {
            level_names: vec![],
            level: Level::constant(1),
            params: vec![],
            sorts: vec![SortSig {
                name: "X".into(),
                indices: vec![],
            }],
            cons: vec![con("leaf", vec![]), con("tag", vec![tagged, rest]), p],
        }
    }
    // the declaration admitted with the face `leaf`, written out with `tag e leaf` in its place, `e`
    // being `levels` arrows deep
    fn forged(levels: usize) -> Vec<u8> {
        let mut g = judged(Globals::on(antt_terms::StackBudget::UNLIMITED));
        let apply = |g: &Globals, data: DataId, con, args: &[TmId]| {
            (g.terms()).add(Tm::Con(ConRef { data, con }, g.terms().args(args)))
        };
        let leaf = apply(&g, g.next_data_id(), 0, &[]);
        let honest = sig(&g, leaf);
        let x = g.add_data(&honest).expect("admitted");
        let ts = g.terms();
        let type0 = ts.add(Tm::Type(ts.level(Level::constant(0))));
        let deep = (0..levels).fold(type0, |b, _| ts.add(Tm::Pi(ts.name("_"), type0, b)));
        let face = apply(&g, x, 1, &[deep, apply(&g, x, 0, &[])]);
        let other = sig(&g, face);
        crate::binary::encode(&g, &[ItemRef::Data(x)], &|_| Some(other.clone())).expect("encodable")
    }
    const STACK: usize = 8 << 20;
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            let limits = Limits::on(StackBudget::at_thread_entry(STACK));
            let bytes = forged(300_000);
            let session = || opened(Globals::with_limits(limits));
            let checked = session().load_items(&bytes, "", &Pool::new(0), Schedule::Fifo);
            let grant = TrustedAdmission::granted_by_the_user();
            let on_trust = session().load_items_trusted(&bytes, "", grant);
            for answer in [checked, on_trust] {
                let e = answer.expect_err("refused");
                assert_eq!(
                    e.kind,
                    FrontErrorKind::Kernel(ErrorKind::ResourceLimit),
                    "{e}"
                );
            }
        })
        .expect("a thread")
        .join()
        .expect("refused without overflowing");
}

/// Bytes can give many path constructors ONE face: here fifty thousand share half a million nodes.
/// The reader's test of what a boundary may name walks each node once, and the kernel then refuses
/// the declaration, whose faces are that large as trees, all within seconds. Walking the face once
/// per constructor is 2.6·10¹⁰ visits with the same answer at the end, so only the time tells: the
/// load runs on a thread of its own, which is given far longer than it needs.
#[test]
fn bytes_in_which_many_constructors_share_a_face_are_refused_promptly() {
    use antt_terms::Globals;
    use antt_terms::data::{ConSig, DataSig, FieldSig, SortSig};
    use antt_terms::globals::ItemRef;
    use antt_terms::store::Limits;
    use antt_terms::syntax::{ConRef, DataId, Ix, Tm, TmId};
    // data X : Type 0 where leaf : X; node : X → X → X; p₀ … : (i : 𝕀) → X [i = 0 ↦ face]
    fn sig(g: &Globals, paths: usize, face: TmId) -> DataSig {
        let ts = g.terms();
        let con = |name: String, fields: &[&str]| ConSig {
            name,
            fields: (fields.iter())
                .map(|f| FieldSig::Rec {
                    name: (*f).into(),
                    doms: vec![],
                    sort: 0,
                    indices: vec![],
                })
                .collect(),
            sort: 0,
            target_indices: vec![],
            dims: vec![],
            boundary: vec![],
        };
        let at_zero = ts.add(Tm::CofEq(ts.add(Tm::Var(Ix(0))), ts.add(Tm::I0)));
        let mut cons = vec![con("leaf".into(), &[]), con("node".into(), &["l", "r"])];
        cons.extend((0..paths).map(|k| {
            let mut p = con(format!("p{k}"), &[]);
            p.dims = vec!["i".into()];
            p.boundary = vec![(at_zero, face)];
            p
        }));
        DataSig {
            level_names: vec![],
            level: antt_terms::level::Level::constant(0),
            params: vec![],
            sorts: vec![SortSig {
                name: "X".into(),
                indices: vec![],
            }],
            cons,
        }
    }
    fn apply(g: &Globals, data: DataId, con: u32, args: &[TmId]) -> TmId {
        (g.terms()).add(Tm::Con(ConRef { data, con }, g.terms().args(args)))
    }
    // a balanced tree of `node`s, nothing shared inside it
    fn bushy(g: &Globals, x: DataId, levels: u32) -> TmId {
        if levels == 0 {
            return apply(g, x, 0, &[]);
        }
        let (l, r) = (bushy(g, x, levels - 1), bushy(g, x, levels - 1));
        apply(g, x, 1, &[l, r])
    }
    // the declaration admitted with one path constructor whose face is `leaf`, written out with
    // fifty thousand that share the tree
    let mut g = judged(Globals::on(antt_terms::StackBudget::UNLIMITED));
    let leaf = apply(&g, g.next_data_id(), 0, &[]);
    let honest = sig(&g, 1, leaf);
    let x = g.add_data(&honest).expect("admitted");
    let other = sig(&g, 50_000, bushy(&g, x, 18));
    let bytes = crate::binary::encode(&g, &[ItemRef::Data(x)], &|_| Some(other.clone()))
        .expect("encodable");

    let (done, answer) = std::sync::mpsc::channel();
    let load = std::thread::spawn(move || {
        let limits = Limits::on(antt_terms::StackBudget::UNLIMITED).with_max_steps(100_000);
        let e = opened(Globals::with_limits(limits))
            .load_items(&bytes, "", &Pool::new(0), Schedule::Fifo)
            .expect_err("refused");
        assert_eq!(
            e.kind,
            FrontErrorKind::Kernel(ErrorKind::ResourceLimit),
            "{e}"
        );
        // (nobody is waiting any more if this comes after the five minutes)
        let _ = done.send(());
    });
    match answer.recv_timeout(std::time::Duration::from_secs(300)) {
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            panic!(
                "no answer in five minutes: is the reader walking the face once per constructor?"
            )
        }
        // (it answered, or failed in words of its own)
        _ => load
            .join()
            .unwrap_or_else(|failure| std::panic::resume_unwind(failure)),
    }
}

/// A reader that knows whose items the bytes hold refuses an item named under anything else.
#[test]
fn an_item_must_be_named_under_the_readers_prefix() {
    let first = load(TRUSTED).unwrap();
    let bytes = encode_session(&first);
    let load_under = |under: &str| {
        let mut s = session(antt_terms::StackBudget::UNLIMITED);
        s.load_items(&bytes, under, &Pool::new(0), Schedule::Fifo)
            .map(|_| s)
    };
    let any = load_under("").expect("any name");
    assert!(any.globals().lookup("add").is_some());
    let e = load_under("Other.").err().expect("refused");
    assert!(e.message.contains("is not named under the module"), "{e}");
    let (g, sig) = (first.globals(), |x| first.data_sig(x).cloned());
    crate::binary::read_back(&bytes, g, &item_refs(&first), &sig, "Other.").expect_err("refused");
}

/// Hand-made bodies, a few bytes each after the tables, for the refusals a damaged real file is
/// unlikely to hit: a child at distance 0 (the node itself) or past the first node, an external
/// reference no session holds, a string index past the table, a definition naming itself or a
/// later item, an unknown tag. Each is a `Parse` error naming the byte with nothing admitted —
/// and the audit listing, which reads the same bytes with its own reader, neither loops nor
/// panics on any of them, nor lists an item with a part left out.
#[test]
fn hand_made_binary_bodies_are_refused_cleanly() {
    use crate::binary::tag;
    // u8-sized LEB128 only: every number here is < 128
    fn body(strings: &[&str], refs: &[&[u8]], item: &[u8]) -> Vec<u8> {
        let mut b: Vec<u8> = crate::binary::MAGIC.to_vec();
        b.push(strings.len() as u8);
        for s in strings {
            b.push(s.len() as u8);
            b.extend_from_slice(s.as_bytes());
        }
        b.extend_from_slice(&[2, 1, 0, 0, 0]); // levels: [1], [0] (constant, no summands)
        b.push(refs.len() as u8);
        for r in refs {
            b.extend_from_slice(r);
        }
        b.push(1); // one item
        b.extend_from_slice(item);
        b
    }
    // a definition "f : Type 1 = <nodes[body]>": DEF, name 0, no level names, T, N, nodes, ty, body
    let def = |nodes: &[&[u8]], ty: u8, bd: u8| -> Vec<u8> {
        let mut v = vec![0u8, 0, 0, ty + 1, nodes.len() as u8];
        for n in nodes {
            v.extend_from_slice(n);
        }
        v.push(ty);
        v.push(bd);
        v
    };
    let ty1: &[u8] = &[tag::TYPE, 0];
    let ty0: &[u8] = &[tag::TYPE, 1];
    let good = body(&["f"], &[], &def(&[ty1, ty0], 0, 1));
    let mut s = session(antt_terms::StackBudget::UNLIMITED);
    s.load_items(&good, "", &Pool::new(0), Schedule::Fifo)
        .expect("the well-formed hand-made body loads");
    assert!(s.globals().lookup("f").is_some());
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "a child at distance 0",
            body(&["f"], &[], &def(&[ty1, ty0, &[tag::APP, 0, 1]], 0, 2)),
        ),
        (
            "a child past the first node",
            body(&["f"], &[], &def(&[ty1, ty0, &[tag::APP, 3, 1]], 0, 2)),
        ),
        (
            "an external definition no session holds",
            body(
                &["f", "No.Such.thing"],
                &[&[0, 1]], // EXT_DEF "No.Such.thing"
                &def(&[ty1, &[tag::DEF, 0, 0]], 0, 1),
            ),
        ),
        (
            "a string index past the table",
            body(&["f"], &[], &def(&[ty1, &[tag::LAM, 5, 1]], 0, 1)),
        ),
        (
            "a definition naming itself",
            body(&["f"], &[&[4, 0]], &def(&[ty1, &[tag::DEF, 0, 0]], 0, 1)), // LOCAL_DEF 0
        ),
        (
            "a definition naming a later item",
            body(&["f"], &[&[4, 3]], &def(&[ty1, &[tag::DEF, 0, 0]], 0, 1)),
        ),
        (
            "an unknown term tag",
            body(&["f"], &[], &def(&[ty1, &[200, 1]], 0, 1)),
        ),
        (
            "a root index past the nodes",
            body(&["f"], &[], &def(&[ty1, ty0], 0, 9)),
        ),
    ];
    for (what, bytes) in cases {
        let mut s = session(antt_terms::StackBudget::UNLIMITED);
        let e = s
            .load_items(&bytes, "", &Pool::new(0), Schedule::Fifo)
            .err()
            .unwrap_or_else(|| panic!("{what}: loaded"));
        assert_eq!(e.kind, FrontErrorKind::Parse, "{what}: {e}");
        assert!(e.message.contains("at byte"), "{what}: {e}");
        assert!(
            s.items().is_empty() && s.globals().lookup("f").is_none(),
            "{what}"
        );
        s.load(TRUSTED)
            .unwrap_or_else(|e| panic!("{what}: session unusable afterward: {e}"));
        // the listing reads the same bytes standalone: an error, never a hang, and never a listing with
        // a stand-in in it (a reference to something no session holds is written as it is)
        assert_eq!(
            print_listing(&bytes).is_ok(),
            what == "an external definition no session holds",
            "{what}"
        );
    }
    assert!(print_listing(&good).unwrap().contains("f : (Type 1)"));
    // A ladder of shared nodes, 2²⁴ nodes as a tree, under a binder spelled like the mark the printer
    // writes where it stops, so that a listing cut short would read as a good term: there is none.
    let mut nodes: Vec<&[u8]> = vec![ty1, &[tag::VAR, 0]];
    nodes.extend(std::iter::repeat_n(&[tag::APP, 1, 1][..], 23));
    nodes.push(&[tag::LAM, 1, 1]);
    let ladder = body(&["f", "‹…›"], &[], &def(&nodes, 0, 25));
    let e = print_listing(&ladder).expect_err("no listing");
    assert!(
        e.message
            .contains("`f` has no listing: written out as a tree"),
        "{e}"
    );
    // (nothing is wrong with those bytes)
    assert!(e.at_a_limit, "{e}");
    let stack = antt_terms::StackBudget::UNLIMITED;
    let (text, left) = crate::binary::print_passing_over(&ladder, stack).expect("comments");
    assert!(
        text.lines()
            .all(|it| it.is_empty() || it.starts_with("-- ")),
        "{text:.200}"
    );
    assert!(
        text.ends_with("\n-- f : (Type 1)\n\n") && left.len() == 1,
        "{text:.200}"
    );
    // the other refusals that are the listing's own: each finds the bytes at fault
    let refused = |bytes: &[u8]| {
        let e = print_listing(bytes).expect_err("no listing");
        assert!(!e.at_a_limit, "{e}");
        e.message
    };
    let trailing = [&good[..], &[0]].concat();
    assert!(refused(&trailing).contains("bytes after the last item"));
    // (a name that holds a double quote or a line end is written by its escapes)
    for (name, written) in [
        ("a\"b", "\"a\\u{22}b\""),
        ("a\nb", "\"a\\u{a}b\""),
        ("", "\"\""),
    ] {
        let named = body(
            &["f", name],
            &[],
            &def(&[ty1, &[tag::VAR, 0], &[tag::LAM, 1, 1]], 0, 2),
        );
        let listing = print_listing(&named).expect("a listing");
        assert!(
            listing.contains(&format!("f = (lam {written} {written})")),
            "{listing}"
        );
    }
    let unbound = body(&["f"], &[], &def(&[ty1, &[tag::VAR, 3]], 0, 1));
    assert!(refused(&unbound).contains("`f` has no listing: the file is malformed"));
    let unbound = body(&["a\nb"], &[], &def(&[ty1, &[tag::VAR, 3]], 0, 1));
    assert!(refused(&unbound).contains("`a\\u{a}b` has no listing"));
    let no_such_level = body(&["f"], &[], &def(&[ty1, &[tag::TYPE, 9]], 0, 1));
    assert!(refused(&no_such_level).contains("`f` has no listing: the file is malformed"));
}

/// The core-format editor front end, given an arena that cannot be reserved (more nodes than the
/// 32-bit term ids can number), answers with one diagnostic and says it did not begin.
#[test]
fn an_editor_session_that_cannot_be_opened_is_one_diagnostic() {
    use antt_ide::Analysis;
    let arena = antt_terms::syntax::ArenaCapacity {
        nodes: 1 << 32,
        ..antt_terms::syntax::ArenaCapacity::SMALL
    };
    let a = antt_terms::with_large_stack(move |stack| {
        let pool = crate::Pool::new(0);
        crate::ide::analyze_in("def x : Type 1 := Type 0\n", &pool, stack, arena, &opened)
    });
    let said = a.refused().expect("the analysis did not begin");
    assert!(
        said.starts_with("nothing in this file was checked: cannot open a session's term arena (4294967296 term nodes, "),
        "{said}"
    );
    let ds = a.diagnostics();
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(
        (ds[0].kind.as_str(), ds[0].message.as_str()),
        ("ResourceLimit", said.as_str())
    );
    assert!(a.tokens().is_empty());
}

/// The note an editor adds to the kernel's full-arena refusal: one wording when the arena follows
/// an address-space limit, another when it is the largest; nothing for any other message.
#[test]
fn the_editor_s_note_on_a_full_arena_says_what_to_do() {
    use antt_terms::syntax::ArenaCapacity;
    let full = "the session's term arena is full: its table of term nodes has no room for more in the 65536 …";
    let limited = crate::editor_arena_full_note(full, ArenaCapacity::with_nodes(1 << 16)).unwrap();
    assert!(!limited.contains("  "), "{limited}");
    assert!(limited.contains("take no `--arena-nodes`") && limited.contains("raise that limit"));
    let fixed = crate::editor_arena_full_note(full, ArenaCapacity::LARGE).unwrap();
    assert!(
        fixed.contains(&format!(
            "fixed at {} term nodes",
            ArenaCapacity::LARGE.nodes
        )) && fixed.contains("antt check --arena-nodes N")
    );
    assert_eq!(
        crate::editor_arena_full_note("stopped at the step limit", ArenaCapacity::LARGE),
        None
    );
}

/// What [`crate::words::in_words`] says of each kind of limit, whole, with each wording that its figures choose between.
#[test]
fn a_limit_in_words_says_these_sentences() {
    use antt_terms::store::{Limits, Resource, ResourceLimitExceeded, TOIL_PER_STEP};
    use antt_terms::syntax::{ArenaFull, ArenaTable};
    let full = |table| Resource::TermArena(ArenaFull::Table { table, entries: 8 });
    let says = |resource, bytes, limit, steps| {
        let limit = ResourceLimitExceeded {
            resource,
            bytes,
            limit,
            steps,
        };
        crate::words::in_words(&limit).to_string()
    };
    assert_eq!(
        says(Resource::StoreBytes, 0, Limits::DEFAULT_MAX_BYTES, 0),
        "the task's values outgrew the memory limit (8GiB per task, the default): if the computation is genuinely this large, raise the limit; usually it unfolds much further than was meant"
    );
    assert_eq!(
        says(Resource::StoreBytes, 0, 300 << 20, 0),
        "the task's values outgrew the memory limit (300MiB per task; the default is 8GiB): if the computation is genuinely this large, raise the limit; usually it unfolds much further than was meant"
    );
    assert_eq!(
        says(Resource::StoreBytes, 0, 1000, 0),
        "the task's values outgrew the memory limit (under 1MiB per task; the default is 8GiB): if the computation is genuinely this large, raise the limit; usually it unfolds much further than was meant"
    );
    assert_eq!(
        says(Resource::Stack, 0, 1 << 30, 0),
        "deep recursion: checking this needs more than the 1024 MiB of stack the checker runs with — the terms or values involved are nested deeper than it can follow (a limit of this build of the checker, not a judgment about the input; inputs close to it may pass on one build and not another)"
    );
    assert_eq!(
        says(Resource::Rows, 5 << 20, 1000, 77),
        "checking this built more values than the checker can address (one of its value tables would pass 1000 rows — 5 MiB of values, after 77 steps): no memory budget admits a computation this large; it has to compute less"
    );
    assert!(says(Resource::Rows, 0, 0, 0).contains("(one of its value tables is full — "));
    assert!(says(Resource::Ids, 0, 0, 0).contains("(one of its lists is full)"));
    assert_eq!(
        says(Resource::Ids, 0, 4294967295, 0),
        "checking this made more things than the checker can tell apart (one of its lists would pass 4294967295 entries): no memory budget admits a computation this large; it has to compute less"
    );
    assert_eq!(
        says(Resource::TermArena(ArenaFull::Commit), 0, 0, 0),
        "the operating system would not commit more memory to the session's term arena (the system's commit limit under strict overcommit accounting, or a memory limit on the process), so what was being elaborated or checked is refused — free memory on the machine or raise the limit, then re-run"
    );
    assert_eq!(
        says(Resource::TermArena(ArenaFull::IdSpace), 0, 4294967295, 0),
        "this session has built as many terms as the checker can address (4294967295 entries in one of its term tables), so what was being elaborated or checked is refused — split the library (its dependencies load into the same session) rather than retry"
    );
    assert_eq!(
        says(Resource::TermArena(ArenaFull::ScratchIds), 0, 1 << 31, 0),
        "this run has built and dropped as many temporary terms as the checker can number (2147483648 in one session; a number is never used twice, and threads that work at once lose some), so this is refused, and so is whatever it elaborates or checks next — split the library (its dependencies load into the same session); a session that is kept for long (by a Rust caller) has to be started again"
    );
    assert_eq!(
        says(full(ArenaTable::Nodes), 0, 1 << 16, 0),
        "the session's term arena is full: its table of term nodes has no room for more in the 8 entries reserved for it, so what was being elaborated or checked is refused — re-run with the `antt` command's `--arena-nodes N` set well above this session's N, 65536: the command sizes every table of the arena from N (N reserves address space, not memory). A library caller: a larger `ArenaCapacity` in `Limits::arena`, by `with_nodes(N)` or by the field that sizes this table"
    );
    assert_eq!(
        says(Resource::Memory, 1000, 0, 0),
        "the process could not allocate more memory (one of the checker's tables had grown to under 1 MiB when its growth was refused): the process's address-space or memory limit is reached — raise that limit (ulimit -v, the container's memory cap); if none is set, the computation is too large for this machine"
    );
    assert_eq!(
        says(Resource::Memory, 3 << 20, 0, 0),
        "the process could not allocate more memory (one of the checker's tables had grown to 3 MiB when its growth was refused): the process's address-space or memory limit is reached — raise that limit (ulimit -v, the container's memory cap); if none is set, the computation is too large for this machine"
    );
    assert_eq!(
        says(
            Resource::Toil,
            0,
            TOIL_PER_STEP * Limits::DEFAULT_MAX_STEPS,
            0
        ),
        "stopped after copying or re-reading 1600000000 parts of very large terms (the arguments and projections on one head, the dimensions or faces of one extension type, the definitions of one chain in which each unfolds to the next, the fields or parameters of one record or data type, the levels of one reference), work that steps do not count (an evaluation that never ends also stops here, and a larger limit will not help it). 32 are allowed for each step of the step limit (50000000 steps a task, the default)"
    );
    assert_eq!(
        says(Resource::Toil, 0, TOIL_PER_STEP * 500, 0),
        "stopped after copying or re-reading 16000 parts of very large terms (the arguments and projections on one head, the dimensions or faces of one extension type, the definitions of one chain in which each unfolds to the next, the fields or parameters of one record or data type, the levels of one reference), work that steps do not count (an evaluation that never ends also stops here, and a larger limit will not help it). 32 are allowed for each step of the step limit (500 steps a task, where the default is 50000000)"
    );
    assert_eq!(
        says(
            Resource::Steps,
            0,
            Limits::DEFAULT_MAX_STEPS,
            Limits::DEFAULT_MAX_STEPS
        ),
        "stopped at the step limit (50000000 steps a task, the default)"
    );
    assert_eq!(
        says(Resource::Steps, 0, 500, 250),
        "stopped at the step limit (500 steps a task, where the default is 50000000)"
    );
    assert_eq!(
        says(Resource::Steps, 0, 500, 100),
        "stopped at the step limit (500 steps a task, where the default is 50000000): it had taken only 100 steps, and one operation alone was charged more than the 400 left. A higher limit helps only if it covers that charge; some charges pass every limit (antt's docs/slow-checks.md, \"One charge too large\")"
    );
    let name = |table| match table {
        ArenaTable::Nodes => "table of term nodes",
        ArenaTable::Levels => "table of universe levels",
        ArenaTable::LevelAtoms => "table of universe-level data",
        ArenaTable::Literals => "table of literals",
        ArenaTable::LiteralBytes => "table of literal bytes",
        ArenaTable::Names => "table of binder and field names",
        ArenaTable::NameBytes => "table of name bytes",
        ArenaTable::Fields => "table of record fields",
        ArenaTable::LevelArgs => "table of level arguments",
        ArenaTable::Args => {
            "table of arguments (constructors' arguments and the operands of cubical operations)"
        }
    };
    for table in [
        ArenaTable::Nodes,
        ArenaTable::Levels,
        ArenaTable::LevelAtoms,
        ArenaTable::Literals,
        ArenaTable::LiteralBytes,
        ArenaTable::Names,
        ArenaTable::NameBytes,
        ArenaTable::Fields,
        ArenaTable::LevelArgs,
        ArenaTable::Args,
    ] {
        let said = says(full(table), 0, 1 << 16, 0);
        let begins = format!(
            "the session's term arena is full: its {} has no room for more",
            name(table)
        );
        assert!(said.starts_with(&begins), "{said}");
    }
}

/// What [`crate::words::in_words`] says of a trust report, and of each refusal of the native flag's argument, whole.
#[test]
fn a_trust_report_and_the_native_flags_refusals_in_words() {
    use antt_terms::globals::{NativeAnswers, TrustReport};
    use antt_terms::native::NativeSelectError;
    let says = |report: &TrustReport| crate::words::in_words(report).to_string();
    assert_eq!(
        says(&TrustReport::default()),
        "nothing was admitted but what is built in"
    );
    let assumed = TrustReport {
        withheld: Vec::new(),
        assumed: vec!["a".into(), "b".into()],
        ..TrustReport::default()
    };
    assert_eq!(
        says(&assumed),
        "assumed (a type with no body): a, b; installed on trust (not checked in this session): none; native extensions: none; definitions computed natively on literals: none; items in whose check an extension answered (for which definitions; literals of which types): none"
    );
    let answers = |item: &str, operations: &[&str], literals: &[&str]| NativeAnswers {
        item: item.into(),
        operations: operations.iter().map(|&name| name.into()).collect(),
        literals: literals.iter().map(|&name| name.into()).collect(),
    };
    let natively = TrustReport {
        withheld: Vec::new(),
        assumed: vec![],
        on_trust: vec!["t".into()],
        native_extensions: vec!["nat", "list"],
        native_operations: vec!["add".into()],
        native_answers: vec![answers("x", &["add"], &[]), answers("y", &[], &["ℕ", "L"])],
        decided_by: None,
    };
    assert_eq!(
        says(&natively),
        "assumed (a type with no body): none; installed on trust (not checked in this session): t; native extensions: nat, list; definitions computed natively on literals: add; items in whose check an extension answered (for which definitions; literals of which types): x (add; none), y (none; ℕ, L)"
    );
    let unknown = |known| NativeSelectError::Unknown {
        name: "int".into(),
        known,
    };
    for (refused, want) in [
        (
            NativeSelectError::EmptyName {
                spec: "nat,".into(),
            },
            r#"--allow-native-ext takes a comma-separated list of extension names; "nat," has an empty one"#,
        ),
        (
            unknown(vec![]),
            r#"--allow-native-ext: no native extension is named "int" (this build has none)"#,
        ),
        (
            unknown(vec!["nat", "list"]),
            r#"--allow-native-ext: no native extension is named "int"; the available ones are nat, list"#,
        ),
        (
            NativeSelectError::NamedTwice { name: "nat".into() },
            r#"--allow-native-ext: "nat" is named twice"#,
        ),
        (
            NativeSelectError::MissingRequirement {
                name: "list",
                requires: "nat",
            },
            r#"--allow-native-ext: "list" requires "nat"; name it too (nat,list)"#,
        ),
    ] {
        assert_eq!(crate::words::in_words(&refused).to_string(), want);
    }
}

/// Only antt's own programs check a core text, so a refusal at a limit there ends in the `antt` command's flag. Programs that
/// link antt-elab also load a checked file's items, and have no such flag: of those the same refusal names none.
#[test]
fn a_limits_flag_is_told_of_a_text_and_not_of_a_checked_files_items() {
    let bytes = encode_session(&load(TRUSTED).unwrap());
    let tight = || {
        let limits = antt_terms::store::Limits::on(antt_terms::StackBudget::UNLIMITED);
        opened(antt_terms::Globals::with_limits(limits.with_max_steps(1)))
    };
    let of_the_text = tight().load(TRUSTED).expect_err("refused");
    let of_the_items = tight()
        .load_items(&bytes, "", &Pool::new(0), Schedule::Fifo)
        .expect_err("refused");
    for e in [&of_the_text, &of_the_items] {
        assert_eq!(
            e.kind,
            FrontErrorKind::Kernel(ErrorKind::ResourceLimit),
            "{e}"
        );
        assert!(e.message.contains("the step limit"), "{e}");
    }
    assert!(
        (of_the_text.message).ends_with("; `--step-limit N` sets the step limit"),
        "{of_the_text}"
    );
    assert!(!of_the_items.message.contains("--"), "{of_the_items}");
    // (a refusal as a value, which antt-elab hands to such programs: the flag is to be had by name, and is not in what it displays)
    let mut refusal = crate::refusal::Refusal::new(ErrorKind::ResourceLimit, "stopped");
    refusal.limit = Some(antt_terms::store::Resource::Steps);
    assert_eq!(refusal.to_string(), "ResourceLimit: stopped");
    assert_eq!(
        refusal.for_the_command(),
        "stopped; `--step-limit N` sets the step limit"
    );
}

/// The note an editor adds to a refusal at the step limit or the memory limit. The flags that set those limits, which are
/// said after the refusal, are flags that `antt lsp` does not take, and `antt info` only the first.
#[test]
fn the_editor_s_note_on_the_step_and_memory_limits_says_what_to_do() {
    use antt_terms::store::{Limits, Resource, ResourceLimitExceeded};
    use antt_terms::syntax::{ArenaCapacity, ArenaFull, ArenaTable};
    const NOTE: &str = "`antt lsp` takes neither `--step-limit` nor `--memory-limit`: `antt check` \
                        with the flag";
    // (the refusal names no flag: the `antt` command, `antt-export` and the editor service say it after the refusal)
    let steps = ResourceLimitExceeded {
        resource: Resource::Steps,
        bytes: 0,
        limit: Limits::DEFAULT_MAX_STEPS,
        steps: Limits::DEFAULT_MAX_STEPS,
    };
    assert!(!crate::words::in_words(&steps).to_string().contains("--"));
    let refusal = crate::words::for_the_command(&steps);
    assert!(
        refusal.ends_with("; `--step-limit N` sets the step limit"),
        "{refusal}"
    );
    let shown = crate::with_editor_note(refusal.clone(), ArenaCapacity::LARGE);
    assert!(
        shown.starts_with(&refusal) && shown.contains(NOTE),
        "{shown}"
    );
    assert!(!shown.contains("--arena-nodes"), "{shown}");
    let memory = ResourceLimitExceeded {
        resource: Resource::StoreBytes,
        bytes: Limits::DEFAULT_MAX_BYTES,
        limit: Limits::DEFAULT_MAX_BYTES,
        steps: 1_000,
    };
    assert!(!crate::words::in_words(&memory).to_string().contains("--"));
    let memory = crate::words::for_the_command(&memory);
    assert!(
        memory.ends_with("; `--memory-limit SIZE` sets the memory limit"),
        "{memory}"
    );
    let memory_shown = crate::with_editor_note(memory.clone(), ArenaCapacity::LARGE);
    assert!(
        memory_shown.starts_with(&memory)
            && memory_shown.contains(NOTE)
            && !memory_shown.contains("  "),
        "{memory_shown}"
    );
    let full = crate::words::in_words(&ResourceLimitExceeded {
        resource: Resource::TermArena(ArenaFull::Table {
            table: ArenaTable::Nodes,
            entries: 1 << 16,
        }),
        bytes: 0,
        limit: 1 << 16,
        steps: 0,
    })
    .to_string();
    let arena = crate::with_editor_note(full.clone(), ArenaCapacity::LARGE);
    assert!(
        arena.starts_with(&full) && arena.contains("take no `--arena-nodes`"),
        "{arena}"
    );
    assert!(!arena.contains("--step-limit"), "{arena}");
    // (a string continuation lost in an edit leaves its indentation inside the message)
    assert!(
        !shown.contains("  ") && !arena.contains("  "),
        "{shown}\n{arena}"
    );
    assert_eq!(crate::editor_limit_flag_note("a mismatch"), None);
    // other messages that suggest a flag get the note too, once even if they suggest both
    assert!(crate::editor_limit_flag_note("a larger `--step-limit N` admits them").is_some());
    let both = "a larger `--step-limit N`; if the memory limit, a larger `--memory-limit SIZE`";
    let both = crate::with_editor_note(both.into(), ArenaCapacity::LARGE);
    assert_eq!(both.matches(NOTE).count(), 1, "{both}");
    // wording a message twice adds nothing the second time
    assert_eq!(
        crate::with_editor_note(shown.clone(), ArenaCapacity::LARGE),
        shown
    );
    assert_eq!(
        crate::with_editor_note(arena.clone(), ArenaCapacity::LARGE),
        arena
    );
}

/// The core-format front end: a session whose arena fills while the text is loaded answers with
/// one diagnostic, the kernel's refusal with the editor's note after it, and not a panic (here
/// the arena is smaller than the largest).
#[test]
fn a_full_arena_in_a_core_format_analysis_says_what_to_do() {
    use antt_ide::Analysis;
    let nest = |depth: usize| format!("{}zero{}", "suc (".repeat(depth), ")".repeat(depth));
    let mut src = "Nat : Type 1\nNat = (N : Type 0) → (N → N) → N → N\n\nzero : Nat\nzero = λ N s z. z\n\nsuc : Nat → Nat\nsuc = λ n N s z. s (n N s z)\n".to_string();
    for d in 0..200 {
        src += &format!("\nx{d} : Nat\nx{d} = {}\n", nest(600));
    }
    let arena = antt_terms::syntax::ArenaCapacity::with_nodes(1 << 16);
    let a = antt_terms::with_large_stack(move |stack| {
        let pool = crate::Pool::new(0);
        crate::ide::analyze_in(&src, &pool, stack, arena, &opened)
    });
    // (a core file's terms enter the arena while its text is loaded, outside any item's check)
    let said = a.refused().expect("the analysis could not go on");
    assert!(
        said.starts_with(
            "this file's analysis stopped, so nothing else is shown for it: the session's term \
             arena is full"
        ) && said.ends_with("so raise that limit and run them again)"),
        "{said}"
    );
    let ds = a.diagnostics();
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(
        (ds[0].kind.as_str(), ds[0].message.as_str()),
        ("ResourceLimit", said.as_str())
    );
}

/// [`crate::binary::print`] with no bound on the stack.
fn print_listing(bytes: &[u8]) -> Result<String, crate::binary::DecodeError> {
    crate::binary::print(bytes, antt_terms::StackBudget::UNLIMITED)
}

/// A level as written is freed by a loop: one nested far deeper than the thread has frames for.
#[test]
fn a_deep_level_is_freed_on_a_small_stack() {
    use crate::ast::RawLevel;
    let on_a_small_stack = std::thread::Builder::new().stack_size(256 << 10);
    let freed = on_a_small_stack.spawn(|| {
        let mut l = RawLevel::Num(0);
        for k in 0..200_000 {
            l = match k % 3 {
                0 => RawLevel::Plus(Box::new(l), 1),
                1 => RawLevel::Max(Box::new(l), Box::new(RawLevel::Num(1))),
                _ => RawLevel::Max(Box::new(RawLevel::Num(2)), Box::new(l)),
            };
        }
        drop(l);
    });
    freed.expect("a thread").join().expect("no panic");
}

/// A binder gets the lowest number that is free, also after a scope has ended and beside a name
/// that the file numbers itself. `DEEP` is large enough that a search costing the nest's depth at
/// each binder makes this test very slow.
#[test]
fn the_listing_numbers_many_binders_of_one_name() {
    const DEEP: usize = 20_000;
    let listing = antt_terms::with_large_stack(|stack| {
        let arrows = "(x : Type 0) → ".repeat(DEEP);
        let small =
            "(x : Type 0) → (x2 : Type 0) → ((x : Type 0) → (x : Type 0) → x2) → (x : Type 0) → x";
        let text = format!("a : Type 1\na = {small}\n\nb : Type 1\nb = {arrows}x\n");
        crate::binary::print(&encode_session(&load(&text).unwrap()), stack).unwrap()
    });
    let ty = "(Type 0)";
    let small =
        format!("(Pi x {ty} (Pi x2 {ty} (Pi _ (Pi x1 {ty} (Pi x3 {ty} x2)) (Pi x1 {ty} x1))))");
    assert!(listing.contains(&small), "{}", &listing[..300]);
    let last = format!("(Pi x{0} {ty} x{0})", DEEP - 1);
    assert!(listing.contains(&last));
}

/// An item that nests too deep for the printing thread's stack has no listing, and the refusal says
/// why. (Without its stack check the listing overflows this thread, which aborts the test run.)
#[test]
fn an_item_too_deep_for_the_stack_has_no_listing() {
    const STACK: usize = 2 * antt_terms::StackBudget::MARGIN;
    let bytes = antt_terms::with_large_stack(|_| {
        let deep = format!("{}zero{}", "suc (".repeat(60_000), ")".repeat(60_000));
        let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";
        encode_session(&load(&format!("{data}n : ℕ\nn = {deep}\n\nm : ℕ\nm = n\n")).unwrap())
    });
    let on_a_small_stack = std::thread::Builder::new().stack_size(STACK);
    let listed = on_a_small_stack.spawn(move || {
        let stack = antt_terms::StackBudget::at_thread_entry(STACK);
        let (rest, _) = crate::binary::print_passing_over(&bytes, stack).expect("the rest");
        assert!(
            rest.contains("\n-- n : ") && rest.contains("\nm = (def n)"),
            "{rest}"
        );
        crate::binary::print(&bytes, stack)
    });
    let refused = listed
        .expect("a thread")
        .join()
        .expect("no panic")
        .expect_err("no listing");
    assert!(
        refused
            .message
            .contains("is nested too deep to be listed on the 2 MiB of stack"),
        "{}",
        refused.message
    );
    assert!(refused.at_a_limit, "{}", refused.message);
}

/// The parser never makes a data clause with two types for three sorts, but a Rust caller can.
/// `build_sig` must return an error; without the check the third sort would silently take the second's type.
#[test]
fn a_clause_with_neither_one_type_nor_one_for_each_sort_is_refused() {
    let src = "data A : Type 0 | B : Type 0 | C : Type 0 where\n  a : A\n";
    let lines = crate::lexer::LineMap::new(src);
    let stack = antt_terms::StackBudget::UNLIMITED;
    let parsed = crate::parser::Parser::clause(src, &lines, 0, src.len(), stack);
    let Ok(crate::ast::Clause::Data(mut clause)) = parsed else {
        panic!("a data declaration");
    };
    assert_eq!((clause.names.len(), clause.sort_tys.len()), (3, 3));
    let globals = antt_terms::Globals::on(antt_terms::StackBudget::UNLIMITED);
    let declared = crate::scope::Declared::default();
    let env = || crate::scope::NameEnv {
        globals: &globals,
        declared: &declared,
    };
    assert!(crate::data::build_sig(src, env(), &clause, None).is_ok());
    clause.sort_tys.pop();
    let refused = crate::data::build_sig(src, env(), &clause, None).expect_err("refused");
    assert_eq!(refused.kind, FrontErrorKind::Parse);
    assert!(
        refused
            .message
            .contains("holds 2 declared types for 3 sorts"),
        "{}",
        refused.message
    );
}

/// Which operand in operator form stands with no parentheses around it, case by case ([`crate::show::Operator::takes_bare`]). That each
/// such text is read back as the tree that was printed is held where the surface language is read: antt-elab's
/// `what_is_printed_with_fewer_parentheses_is_read_back_as_the_same_tree`.
#[test]
fn an_operand_stands_bare_by_the_two_fixities() {
    use crate::show::{Assoc, Fixity, Operator, Place};
    let op = |name: &str, fixity: Option<(Assoc, u32)>| {
        Operator::named(name, fixity.map(|(assoc, level)| Fixity { assoc, level }))
    };
    let (l, r, n) = (Assoc::Left, Assoc::Right, Assoc::Non);
    let plus = op("◌+◌", Some((l, 6)));
    let minus = op("◌∸◌", Some((l, 6)));
    let times = op("◌*◌", Some((l, 7)));
    let cons = op("◌∷◌", Some((r, 5)));
    let snoc = op("◌∺◌", Some((l, 5)));
    let equals = op("◌≡◌", Some((n, 4)));
    let not = op("¬◌", Some((n, 3)));
    let root = op("√◌", Some((n, 8)));
    let bang = op("◌†", Some((n, 9)));
    let closed = op("⟦◌⟧", None);
    let unranked = op("◌⊕◌", None);
    let ite = op("if◌then◌else◌", Some((n, 1)));
    // between two parts anything stands bare
    for operand in [plus, equals, not, bang, closed, unranked, ite] {
        assert!(ite.takes_bare(Place::Between, operand), "{operand:?}");
        assert!(closed.takes_bare(Place::Between, operand), "{operand:?}");
    }
    for (own, first, operand, bare) in [
        // tighter, on either side; looser, on neither
        (plus, true, times, true),
        (plus, false, times, true),
        (times, true, plus, false),
        (times, false, plus, false),
        // as tight: on the side to which both associate, and there alone
        (plus, true, plus, true),
        (plus, false, plus, false),
        (plus, true, minus, true),
        (cons, false, cons, true),
        (cons, true, cons, false),
        // as tight, and they associate otherwise or not at all
        (cons, false, snoc, false),
        (snoc, true, cons, false),
        (equals, true, equals, false),
        (equals, false, equals, false),
        // a prefix or a postfix operand has to bind tighter
        (plus, true, root, true),
        (plus, false, root, true),
        (plus, true, not, false),
        (plus, false, not, false),
        (plus, true, bang, true),
        (not, false, not, false),
        // … also where it has the very fixity of the operator around it, and stands on the side to which that one associates
        (cons, false, op("◌‡", Some((r, 5))), false),
        (cons, false, op("∇◌", Some((r, 5))), false),
        (snoc, true, op("∇◌", Some((l, 5))), false),
        (op("∇◌", Some((r, 5))), false, cons, false),
        // places at both ends and between: infix
        (op("◌⟨◌⟩◌", Some((l, 6))), true, plus, true),
        (plus, true, op("◌⟨◌⟩◌", Some((l, 6))), true),
        (plus, false, op("◌⟨◌⟩◌", Some((l, 6))), false),
        // under a prefix operator, and under a postfix one
        (not, false, plus, true),
        (root, false, plus, false),
        (bang, true, times, false),
        // a closed operand always; one of which a fixity is not known, never
        (times, true, closed, true),
        (unranked, false, closed, true),
        (plus, true, unranked, false),
        (unranked, true, times, false),
    ] {
        let place = if first { Place::First } else { Place::Last };
        assert_eq!(
            own.takes_bare(place, operand),
            bare,
            "{own:?} {place:?} {operand:?}"
        );
    }
}

/// A text that is too long gives up what stands in its innermost brackets first, so what is left shows the term's shape. A bracket in a string or in an
/// escaped name is no bracket. With nothing left to empty it is cut, at a character's boundary.
#[test]
fn a_text_is_cut_by_its_brackets() {
    use crate::show::cut_by_brackets as cut;
    let text = "f (g (h (k a b c d) b) c) {A = List (Vec n)} [x ↦ (y z)]";
    assert_eq!(cut(text, text.len()), text);
    assert!(matches!(
        cut(text, text.len()),
        std::borrow::Cow::Borrowed(_)
    ));
    assert_eq!(
        cut(text, text.len() - 1),
        "f (g (h (…) b) c) {A = List (Vec n)} [x ↦ (y z)]"
    );
    assert_eq!(cut(text, 44), "f (g (…) c) {A = List (…)} [x ↦ (y z)]");
    assert_eq!(cut(text, 43), "f (…) {…} […]");
    // (too long with every bracket emptied: as much of its beginning as fits, with what that opens closed)
    assert_eq!(cut(text, 12), "f (g (…))");
    assert_eq!(cut("λλλλλλλλλλ", 9), "λλ …");
    assert_eq!(cut("f ⦃o = g a b c⦄ x", 16), "f ⦃…⦄ x");
    assert_eq!(cut("f ⦃o = g", 40), "f ⦃o = g…⦄");
    assert_eq!(cut("f ⦃ab⦄ c d e f g", 12), "f ⦃…⦄");
    // (what is no longer than the mark stays)
    let small = "f [] (x) (g (h a b c d e)) []";
    assert_eq!(cut(small, 24), "f [] (x) (g (…)) []");
    assert_eq!(cut(small, 18), "f [] (x) (…) []");
    // (a text that was cut short before)
    assert_eq!(cut("f (g (h (k a b c d) b) (m (n", 20), "f (g (…) (…))");
    assert_eq!(cut("f (g (h (k a b c d) b) c d e", 20), "f (g (…) c d e…)");
    // (a short bracket that is left open stays, and so does what is open inside it: all of it is closed)
    assert_eq!(cut("((ze", 8), "((…))");
    assert_eq!(cut("a (long long long) (f (", 20), "a (…) (f (…))");
    // (a text that fits and leaves a bracket open; one that ends in a mark gets no second)
    assert_eq!(cut("x : f (a b", 40), "x : f (a b…)");
    assert_eq!(cut("x : f (a b …", 40), "x : f (a b …)");
    assert_eq!(cut("f x y …", 40), "f x y …");
    // (in a string `\` escapes: the quotation does not end at `\"`)
    let escaped = "h (g \"a\\\"b(\") x";
    assert_eq!(cut(escaped, 40), escaped);
    let quoted = "f \"((((\" «a(b» (g (h (k a b c)))";
    assert_eq!(
        cut(quoted, quoted.len() - 1),
        "f \"((((\" «a(b» (g (h (…)))"
    );
}

/// The ways to write an item in a module ([`crate::show::Ways`]): the best is the text of fewest names, then of fewest characters,
/// then the first in the order of the texts, in whatever order the starts were given. At a place the best counts that nothing hides.
#[test]
fn an_item_is_written_in_the_best_way_that_nothing_hides() {
    use crate::show::{Home, Spelling, Start, Ways};
    let start = |node: &str, text: &str| Start {
        node: node.into(),
        text: text.into(),
        module: false,
    };
    let home = Home {
        prefix: "lib.App.".into(),
        ways: Ways::new(vec![
            start("lib.Low.not", "Longer.not"),
            start("lib.Low.not", "a.b.not"),
            start("lib.Low.not", "Zed.not"),
            start("lib.Low.not", "Abc.not"),
            start("lib.Low.not", "not"),
            start("lib.Low.not", "not"),
            start("lib.Low.nothing", "nothing"),
        ]),
        ..Default::default()
    };
    let texts: Vec<&str> = home
        .ways
        .to("lib.Low.not")
        .map(|start| &*start.text)
        .collect();
    assert_eq!(
        texts,
        ["not", "Abc.not", "Zed.not", "Longer.not", "a.b.not"]
    );
    assert_eq!(home.ways.to("lib.Low.no").count(), 0);
    assert_eq!(home.written("lib.Low.not"), "not");
    // (what is written, and how many names hide the best way)
    let at = |name: &str, taken: &[&str]| {
        let hidden = |text: &str| taken.iter().filter(|t| **t == text).count();
        let (written, past) = home.written_where(name, None, &hidden);
        let text = match &written {
            Spelling::As(_) | Spelling::From(_) | Spelling::Behind(..) => {
                written.text(name).into_owned()
            }
            Spelling::Whole => format!("whole: {name}"),
            Spelling::ByName => format!("by name: {name}"),
            Spelling::Through(_) | Spelling::Used(..) | Spelling::OutOfReach(_) => {
                unreachable!("only the copier's caller knows what lies out of reach")
            }
        };
        (text, past)
    };
    assert_eq!(at("lib.Low.not", &[]), ("not".to_string(), 0));
    assert_eq!(at("lib.Low.not", &["not"]), ("Abc.not".to_string(), 0));
    assert_eq!(
        at("lib.Low.not", &["not", "Abc", "Zed"]),
        ("Longer.not".to_string(), 0)
    );
    let all = ["not", "not", "Abc", "Zed", "Longer", "a"];
    assert_eq!(
        at("lib.Low.not", &all),
        ("whole: lib.Low.not".to_string(), 2)
    );
    // (an own item has its own name, and no other way)
    assert_eq!(at("lib.App.f", &[]), ("f".to_string(), 0));
    assert_eq!(at("lib.App.f", &["f"]), ("whole: lib.App.f".to_string(), 1));
    // (an item that nothing shorter stands for)
    assert_eq!(
        at("lib.Far.g", &["lib", "g"]),
        ("by name: lib.Far.g".to_string(), 0)
    );
    // a first name that is bound anew takes its starts away
    let less = home.ways.less(&|first| first == "not" || first == "a");
    let texts: Vec<&str> = less.to("lib.Low.not").map(|start| &*start.text).collect();
    assert_eq!(texts, ["Abc.not", "Zed.not", "Longer.not"]);
    assert_eq!(less.to("lib.Low.nothing").count(), 1);
    // the same by a list of names, also of ways that have lost or gained some since they were asked
    let these = |ways: &Ways, names: &[&str]| ways.less_these(names.iter().copied());
    assert_eq!(these(&home.ways, &["no", "b", "Abc.not"]), None);
    let left = these(&home.ways, &["x", "a", "not", "a"]).expect("two are taken");
    assert_eq!((&left, these(&left, &["a", "not"])), (&less, None));
    let passes = (start("lib.Low.id", "a.id"), Default::default());
    for more in [
        left.clone().and(vec![passes.0.clone()]),
        left.clone().and_at_levels(vec![passes]),
    ] {
        assert_eq!(these(&more, &["a"]).as_ref(), Some(&left));
    }
}

/// [`crate::show::Home::texts`]: the ways to write an item, the best first; an own item's name without the module's prefix; none for what is written whole.
#[test]
fn the_texts_for_an_item_come_the_best_first() {
    use crate::show::{Home, Start, Ways};
    let start = |node: &str, text: &str| Start {
        node: node.into(),
        text: text.into(),
        module: false,
    };
    let home = Home {
        prefix: "lib.App.".into(),
        ways: Ways::new(vec![
            start("lib.Low.not", "Longer.not"),
            start("lib.Low.not", "not"),
            start("lib.Low.not", "Z.not"),
        ]),
        ..Default::default()
    };
    let texts = |name: &'static str| home.texts(name).collect::<Vec<_>>();
    assert_eq!(texts("lib.Low.not"), ["not", "Z.not", "Longer.not"]);
    assert_eq!(texts("lib.App.f"), ["f"]);
    assert_eq!(texts("lib.Low.other"), [""; 0]);
    assert_eq!(home.written("lib.Low.not"), "not");
    assert_eq!(home.written("lib.Low.other"), "lib.Low.other");
}

/// A constructor that is written behind its data type, where the header brings the type under an `as` name: both formats write the
/// type by that name and the constructor by its own. One `as` name is shorter than the type's own name in bytes, one is longer than its whole name, and
/// one is an end of the type's own name.
#[test]
fn a_constructor_behind_a_type_that_has_an_as_name_is_laid_out_in_both_formats() {
    use crate::show::{
        Home, Item, Node, NodeId, Ref, Spelling, Start, Syntax, Term, Ways, layout, layout_as,
    };
    for (own, alias) in [
        ("ℕ", "N"),
        ("ℕ", "A-name-that-is-longer-than-the-whole"),
        ("MyNat", "Nat"),
    ] {
        let whole: std::sync::Arc<str> = format!("lib.Low.{own}").into();
        let home = Home {
            prefix: "lib.App.".into(),
            ways: Ways::new(vec![Start {
                node: whole.clone(),
                text: alias.into(),
                module: false,
            }]),
            ..Default::default()
        };
        let sort = Ref {
            name: whole,
            past: 0,
            private: false,
            rooted: false,
            written: Spelling::As(alias.into()),
            a_part: false,
        };
        let con = Node::Con(Item::BySort(sort, "lib.Low.z".into()), Box::new([]));
        let term = Term::new(vec![con], NodeId(0), None, home);
        let written = format!("{alias}.z");
        assert_eq!(layout(&term, None, None), written);
        assert_eq!(layout_as(Syntax::Surface, &term, None, None), written);
    }
}

/// A term that is read back from bytes still knows that a host has taken the short name of its data type, and knows of no other name.
#[test]
fn a_name_that_is_taken_goes_with_the_term_that_asks_for_it() {
    use crate::show::{Home, Item, Node, NodeId, Ref, Spelling, Term, Ways, layout};
    let carried = |taken: &[&str]| {
        let taken = taken.iter().map(|it| (*it).into()).collect();
        let home = Home {
            prefix: "lib.App.".into(),
            ways: Ways::default().but_no_own_item_by(taken),
            ..Default::default()
        };
        let sort = Ref {
            name: "lib.App.N".into(),
            past: 0,
            private: false,
            rooted: false,
            written: Spelling::ByName,
            a_part: false,
        };
        let con = Node::Con(Item::BySort(sort, "lib.App.z".into()), Box::new([]));
        let term = Term::new(vec![con], NodeId(0), None, home);
        let bytes = crate::wire::bytes_of(&term).expect("carried");
        let back: Term = crate::wire::value_of(&bytes).expect("read back");
        assert_eq!(layout(&back, None, None), layout(&term, None, None));
        (bytes, layout(&back, None, None))
    };
    assert_eq!(carried(&["N", "x"]), carried(&["N"]));
    assert_ne!(carried(&["N"]).1, carried(&["x"]).1);
}

/// The walk goes from an item's node up the tree of whole names, and behind a MODULE's start comes what is left of the name. The way
/// of fewest names counts that nothing hides. An item's start stands for the item alone.
#[test]
fn the_walk_goes_up_from_an_item_to_the_nearest_live_start() {
    use crate::show::{Home, Start, Ways};
    let start = |node: &str, text: &str, module: bool| Start {
        node: node.into(),
        text: text.into(),
        module,
    };
    let home = Home {
        prefix: "lib.App.".into(),
        ways: Ways::new(vec![
            start("lib.A", "Q", true),
            start("lib.A.B", "B", true),
            start("lib.A.B", "a.long.one", true),
            start("lib.A.B.x", "x", false),
            start("lib.A.T", "T", false),
            start("lib.Far.y", "Q.y", false),
        ]),
        ..Default::default()
    };
    // (the item's own name, as it was declared, is what follows `module` and a dot)
    let ways = |module: &str, name: &str| -> Vec<String> {
        assert!(name.starts_with(module));
        (home.ways_to(name, Some(module.len() as u32 + 1)).iter())
            .map(|way| way.text(name).into_owned())
            .collect()
    };
    assert_eq!(
        ways("lib.A.B", "lib.A.B.x"),
        ["x", "B.x", "Q.B.x", "a.long.one.x"]
    );
    assert_eq!(
        ways("lib.A.B", "lib.A.B.z"),
        ["B.z", "Q.B.z", "a.long.one.z"]
    );
    assert_eq!(ways("lib.A", "lib.A.w"), ["Q.w"]);
    // (what another module passes on stands behind the qualifier by a start of its own)
    assert_eq!(ways("lib.Far", "lib.Far.y"), ["Q.y"]);
    // (below an item's start nothing is written behind it; the module's start above serves)
    assert_eq!(ways("lib.A", "lib.A.T"), ["T", "Q.T"]);
    assert_eq!(ways("lib.A", "lib.A.T.below"), ["Q.T.below"]);
    // (a start for a module counts only at the item's own module and above: `B` here is no module, but part of the declared name)
    assert_eq!(ways("lib.A", "lib.A.B.x"), ["x", "Q.B.x"]);
    // (no name is cut within a segment)
    assert_eq!(ways("lib.AB", "lib.AB.x"), [""; 0]);
    assert_eq!(ways("lib.App", "lib.App.f"), ["f"]);
    // (Not through the module's own name. Here the reader's module is `lib.App`, and `L` stands for `lib`, above it.)
    let under = Home {
        ways: Ways::new(vec![
            start("lib", "L", true),
            start("lib.App.Sub", "S", true),
        ]),
        beneath: vec!["lib.App.Sub.".into()],
        ..home.clone()
    };
    let of = |module: &str, name: &str| -> Vec<String> {
        (under.ways_to(name, Some(module.len() as u32 + 1)).iter())
            .map(|way| way.text(name).into_owned())
            .collect()
    };
    assert_eq!(of("lib.App", "lib.App.f"), ["f"]);
    assert_eq!(of("lib.App.Sub", "lib.App.Sub.x"), ["S.x"]);
    assert_eq!(of("lib.Other", "lib.Other.y"), ["L.Other.y"]);
    // what was declared under no name has the item's own starts alone, and so has an item of which nothing is known
    let made: Vec<String> = (home.ways_to("lib.A.B.x", None).iter())
        .map(|way| way.text("lib.A.B.x").into_owned())
        .collect();
    assert_eq!(made, ["x"]);
    assert_eq!(home.ways_to("lib.A.ve.@3", None), []);
    assert_eq!(home.written("lib.A.B.z"), "lib.A.B.z");
    let at = |name: &str, taken: &[&str]| {
        let hidden = |text: &str| taken.iter().filter(|t| **t == text).count();
        let (written, past) = home.written_where(name, Some("lib.A.B.".len() as u32), &hidden);
        (written.text(name).into_owned(), past)
    };
    assert_eq!(at("lib.A.B.x", &["x"]), ("B.x".to_string(), 0));
    assert_eq!(at("lib.A.B.x", &["x", "B"]), ("Q.B.x".to_string(), 0));
    assert_eq!(
        at("lib.A.B.x", &["x", "B", "Q"]),
        ("a.long.one.x".to_string(), 0)
    );
    assert_eq!(
        at("lib.A.B.x", &["x", "B", "Q", "a"]),
        ("lib.A.B.x".to_string(), 1)
    );
}

/// Parentheses round a head that is no point constructor make no difference (docs/listing.md, "What a name means in core text"): the two definitions have one body.
#[test]
fn parentheses_round_a_head_that_is_no_constructor_change_nothing() {
    let s = load(
        "f : (A : Type 0) → A → A → A\nf = λ A a b. a\n\n\
         x : (A : Type 0) → A → A\nx = λ A a. f A a a\n\n\
         y : (A : Type 0) → A → A\ny = λ A a. (((f) A) a) a\n",
    )
    .unwrap();
    let g = s.globals();
    let body = |name: &str| g.body_hash(g.lookup(name).expect("declared"));
    assert_eq!(body("x"), body("y"));
}

/// The examples of docs/listing.md's two paragraphs on parentheses ("What a name means in core text"), one by one. What is read stands under a face that
/// cannot hold, where nothing is typed, and is told from its text without the parentheses by the body's hash.
#[test]
fn the_rule_on_parentheses_example_by_example() {
    const TYPES: &str = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n  cons : ℕ → ℕ → ℕ\n\n\
                         data X {a} : Type a where\n  c : X\n\ng {a} : Type (a + 1)\ng = Type a\n\n";
    let text = |body: &str| {
        format!("{TYPES}t : (r : {{f : ℕ}}) → [0 = 1] → ℕ\nt = λ r. λ [0 = 1]. {body}\n")
    };
    let body = |body: &str| {
        let s = load(&text(body)).unwrap_or_else(|e| panic!("{body}: {e}"));
        s.globals().body_hash(s.globals().lookup("t").expect("t"))
    };
    // a projection, and not the constructor or the built-in
    for (with, without) in [
        ("(ℕ).zero", "ℕ.zero"),
        ("((ℕ)).zero", "ℕ.zero"),
        ("λ ℕ. (ℕ@1).zero", "λ ℕ. ℕ@1.zero"),
        ("(ℕ).suc zero", "ℕ.suc zero"),
    ] {
        assert_ne!(body(with), body(without), "{with}");
    }
    assert_eq!(body("((ℕ)).zero"), body("(ℕ).zero"));
    assert_eq!(kind(&text("(Prim).Equiv")).0, FrontErrorKind::UnboundName);
    // an application of what stands in the parentheses
    for read in ["(suc zero) zero", "(zero) zero", "(ℕ.suc zero) zero"] {
        body(read);
    }
    // a constructor that has not its fields, and level arguments after a `)`
    for refused in [
        "suc zero zero",
        "zero zero",
        "(cons zero) zero",
        "(suc) zero",
        "(suc).f",
        "(g) {0}",
        "(X.c) {0}",
        "(X).c {0}",
        "r.f.f {0}",
    ] {
        assert_eq!(kind(&text(refused)).0, FrontErrorKind::Parse, "{refused}");
    }
    // a `{` after a `)` begins an argument, and parentheses round another name at a head change nothing
    assert_eq!(body("(r).f {x : ℕ}"), body("r.f {x : ℕ}"));
    assert_eq!(body("(r) {}"), body("r {}"));
    assert_eq!(body("(r zero) zero"), body("r zero zero"));
}

/// Which fields of a tuple type a print names: those that a later field's type mentions, be it the next field, a field further on, or one inside a tuple that is the last
/// part. A variable from outside the type names no field.
#[test]
fn a_tuple_types_field_is_named_where_a_later_one_mentions_it() {
    let s = load(
        "P : Type 0 → Type 0\nP = λ A. A\n\n\
         R : Type 0 → Type 0 → Type 0\nR = λ A B. A\n\n\
         next : Type 1\nnext = (A : Type 0) × P A\n\n\
         none : Type 1\nnone = Type 0 × Type 0 × Type 0\n\n\
         far : Type 1\nfar = (A : Type 0) × Type 0 × P A\n\n\
         twice : Type 1\ntwice = (A : Type 0) × P A × P A\n\n\
         deep : Type 1\ndeep = (A : Type 0) × (Type 0 × (Type 0 × P A))\n\n\
         both : Type 1\nboth = (A : Type 0) × ((B : Type 0) × (Type 0 × R A B))\n\n\
         link : Type 1\nlink = (A : Type 0) × (Type 0 × Type 0 × P A)\n\n\
         mid : Type 1\nmid = (A : Type 0) × (Type 0 × P A × Type 0)\n\n\
         lower : Type 1\nlower = (A : Type 0) × (P A × Type 0)\n\n\
         mixed : Type 1\nmixed = (A : Type 0) × Type 0 × (Type 0 × (C : Type 0) × R A C)\n\n\
         first : Type 1\nfirst = ((A : Type 0) × P A) × Type 0\n\n\
         open : Type 0 → Type 1\nopen = λ A. Type 0 × (Type 0 × (Type 0 × P A))\n",
    )
    .unwrap();
    let all = s.print_all(StackBudget::UNLIMITED).unwrap();
    let body = |name: &str| {
        let line = (all.lines().find(|l| l.starts_with(&format!("{name} = ")))).expect("printed");
        &line[name.len() + 3..]
    };
    assert_eq!(body("next"), "(x : Type 0) × P x");
    assert_eq!(body("none"), "Type 0 × Type 0 × Type 0");
    assert_eq!(body("far"), "(x : Type 0) × Type 0 × P x");
    assert_eq!(body("twice"), "(x : Type 0) × P x × P x");
    assert_eq!(body("deep"), "(x : Type 0) × (Type 0 × (Type 0 × P x))");
    assert_eq!(
        body("both"),
        "(x : Type 0) × ((x' : Type 0) × (Type 0 × R x x'))"
    );
    assert_eq!(body("link"), "(x : Type 0) × (Type 0 × Type 0 × P x)");
    assert_eq!(body("mid"), "(x : Type 0) × (Type 0 × P x × Type 0)");
    assert_eq!(body("lower"), "(x : Type 0) × (P x × Type 0)");
    assert_eq!(
        body("mixed"),
        "(x : Type 0) × Type 0 × (Type 0 × (x' : Type 0) × R x x')"
    );
    assert_eq!(body("first"), "((x : Type 0) × P x) × Type 0");
    assert_eq!(body("open"), "λ A. Type 0 × (Type 0 × (Type 0 × P A))");
}

/// How many nodes the plain printer's passes visit to print the body of `name`, declared in `text`.
fn nodes_walked_to_print(text: &str, name: &str) -> u64 {
    let s = load(text).unwrap();
    let d = s.globals().lookup(name).expect("declared");
    let body = s.globals().def(d).expect("a definition").body;
    let p = crate::print::Printer::of(s.globals(), StackBudget::UNLIMITED);
    let _ = p.term(&[], body.term().expect("a body"));
    p.nodes_walked()
}

/// [`crate::print::fields_used`] answers as [`crate::print::occurs`] does at every pair of a chain, and the printer walks a chain once: eight times the pairs, about eight
/// times the nodes, not sixty-four.
#[test]
fn a_chain_of_pairs_is_walked_once() {
    use antt_terms::syntax::Tm;
    // (every third pair's first part is mentioned two pairs further down)
    let chain = |n: usize| {
        let mut text = "Type 0".to_string();
        for k in (0..n).rev() {
            let part = match k >= 3 && k % 3 == 0 {
                true => format!("P a{}", k - 2),
                false => "Type 0".to_string(),
            };
            text = format!("(a{k} : {part}) × ({text})");
        }
        format!("P : Type 0 → Type 0\nP = λ A. A\n\nchain : Type 1\nchain = {text}\n")
    };
    let walked = move |n: usize| {
        let s = load(&chain(n)).unwrap();
        let ts = s.globals().terms();
        let d = s.globals().lookup("chain").expect("declared");
        let body = s.globals().def(d).expect("a definition").body;
        let (mut node, mut known, mut pairs) =
            (body.term().expect("a body"), Default::default(), 0);
        let mut free = Default::default();
        while let Tm::RecTy(fs) = ts.get(node) {
            let (used, _) = crate::print::fields_used(ts, node, &mut known, &mut free);
            let rest = ts.field(fs, 1).1;
            assert_eq!(
                (used[0], used[1]),
                (crate::print::occurs(ts, rest, 0), false),
                "pair {pairs} of {n}"
            );
            assert_eq!(
                used[0],
                pairs % 3 == 1 && pairs + 2 < n,
                "pair {pairs} of {n}"
            );
            (node, pairs) = (rest, pairs + 1);
        }
        assert_eq!(pairs, n);
        nodes_walked_to_print(&chain(n), "chain")
    };
    // (the chains nest deeper than a test's own stack goes)
    let (small, large) = antt_terms::with_large_stack(move |_| (walked(100), walked(800)));
    assert!(
        small > 0 && large <= small * 10,
        "a chain of 800 pairs: {large} nodes walked; one of 100: {small}; wanted more than none, and about eight times as many"
    );
}

/// A chain of types each of which holds the one before it twice, as `(y : Y) → Y` does, is a small graph and a tree of 2ⁿ. The passes that ask which binders are used, and the one
/// that asks which labels hide something, do not walk a part of it once for each number of binders above it. A closed chain is n nodes. In an open one the link under k binders is
/// another node than the link under none, so it is some n² / 2 nodes: eight times the links, about sixty-four times the nodes. The print is capped, as a tree of that size has to
/// be.
#[test]
fn a_chain_that_holds_each_link_twice_is_walked_once() {
    use antt_terms::syntax::{Ix, Tm, TmId};
    #[derive(Clone, Copy, Debug)]
    enum Chain {
        /// `(y : Y) → Y` from `Type 0`
        Closed,
        /// `Y × Y` from `Type 0`
        ClosedPairs,
        /// `{a : Y; b : Y}` from `Type 0`
        ClosedRecords,
        /// from a closed type in which forty variables are in use at once
        ClosedOverAWideType,
        /// `(y : Y) → Y` from a variable of the context
        Open,
        /// `Y × Y` from a variable of the context
        OpenPairs,
        /// `{a : Y; b : Y}` from a variable of the context
        OpenRecords,
        /// `(y : Y) → (z : Type 0) → z → Y`, which uses a binder of its own, from a variable of the context
        OpenAndUsesItsOwnBinder,
        /// from forty variables of the context
        OpenOverFortyVariables,
        /// both of those
        OpenOverFortyAndUsesItsOwnBinder,
    }
    use Chain::*;
    let walked = |n: usize, chain: Chain| {
        let g = antt_terms::Globals::on(StackBudget::UNLIMITED);
        let ts = g.terms();
        let ty0 = ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(0))));
        let var = |i: u32| ts.add(Tm::Var(Ix(i)));
        let pi = |a: TmId, b: TmId| ts.add(Tm::Pi(ts.name("y"), a, b));
        // (forty variables applied to one another, the first of them at index `from + 39`)
        let forty = |from: u32| {
            (0..39)
                .rev()
                .fold(var(from + 39), |f, j| ts.add(Tm::App(f, var(from + j))))
        };
        // (`second` stands under as many binders more than `first` as the link's `stride`)
        let uses_its_own = matches!(
            chain,
            OpenAndUsesItsOwnBinder | OpenOverFortyAndUsesItsOwnBinder
        );
        let stride = if uses_its_own { 3 } else { 1 };
        let link = |first: TmId, second: TmId| match chain {
            ClosedPairs | OpenPairs => ts.add(Tm::RecTy(
                ts.fields(&[(ts.name("0"), first), (ts.name("1"), second)]),
            )),
            ClosedRecords | OpenRecords => ts.add(Tm::RecTy(
                ts.fields(&[(ts.name("a"), first), (ts.name("b"), second)]),
            )),
            _ if uses_its_own => pi(first, pi(ty0, pi(var(0), second))),
            _ => pi(first, second),
        };
        let closed = match chain {
            Closed | ClosedPairs | ClosedRecords => Some(ty0),
            ClosedOverAWideType => Some((0..40).fold(forty(0), |b, _| pi(ty0, b))),
            _ => None,
        };
        let top = match closed {
            // (one node for a link)
            Some(base) => (0..n).fold(base, |below, _| link(below, below)),
            // (row k holds link k under 0, 1, … binders, and each row is a stride shorter than the row before)
            None => {
                let base = |under: u32| match chain {
                    OpenOverFortyVariables | OpenOverFortyAndUsesItsOwnBinder => forty(under),
                    _ => var(under),
                };
                let mut row: Vec<TmId> = (0..=(stride * n) as u32).map(base).collect();
                for _ in 0..n {
                    row = (0..row.len() - stride)
                        .map(|s| link(row[s], row[s + stride]))
                        .collect();
                }
                row[0]
            }
        };
        let scope: Vec<_> = (0..40).map(|k| ts.name(&format!("x{k}"))).collect();
        let p = crate::print::Printer::of(&g, StackBudget::UNLIMITED).with_output_cap(4096);
        let _ = p.term(&scope, top);
        p.nodes_walked()
    };
    for (chain, at_most) in [
        (Closed, 10),
        (ClosedPairs, 10),
        (ClosedRecords, 10),
        (ClosedOverAWideType, 10),
        (Open, 80),
        (OpenPairs, 80),
        (OpenRecords, 80),
        (OpenAndUsesItsOwnBinder, 80),
        (OpenOverFortyVariables, 80),
        (OpenOverFortyAndUsesItsOwnBinder, 80),
    ] {
        let (small, large) =
            antt_terms::with_large_stack(move |_| (walked(25, chain), walked(200, chain)));
        assert!(
            small > 0 && large <= small * at_most,
            "{chain:?}. 200 links: {large} nodes walked; 25 links: {small}; wanted more than none, and at most {at_most} times as many"
        );
    }
}

/// A long chain of arrows over many distinct variables, which shares nothing, is walked in proportion to its length. (The count is of nodes: it does not see what is kept for
/// each.)
#[test]
fn a_chain_over_many_variables_is_walked_once() {
    let walked = |n: usize| {
        let binders: String = (0..n).map(|k| format!("(x{k} : Type 0) → ")).collect();
        let chain: String = (0..n).map(|k| format!("x{k} → ")).collect();
        let text = format!("long : Type 1\nlong = {binders}({chain}x0) → Type 0\n");
        nodes_walked_to_print(&text, "long")
    };
    let (small, large) = antt_terms::with_large_stack(move |_| (walked(100), walked(800)));
    assert!(
        small > 0 && large <= small * 10,
        "800 variables: {large} nodes walked; 100: {small}; wanted more than none, and about eight times as many"
    );
}

/// Below each bound that it is asked for, of index 0 and of the largest, [`crate::print::FreeIndices`] answers as [`crate::print::free_indices`] does, and so does [`crate::print::Occurs`] of each index, at every node of the types and the bodies of a text with λ, Π, pairs, `let`, a path's λ and a
/// tube's binders, and more free variables than are kept for a node, asked from the top down and from the leaves up.
#[test]
fn the_remembered_free_indices_are_those_of_the_walk() {
    let binders: String = (0..40).map(|k| format!("(x{k} : Type 0) → ")).collect();
    let chain: String = (0..40).map(|k| format!("x{k} → ")).collect();
    let s = load(&format!(
        "A : Type 1\nA = Type 0\n\nf : (X : Type 0) → (X → X → X) → X → X\nf = λ X g x. g (g x x) (g x x)\n\n\
         p : (X : Type 0) → (Y : X → Type 0) → Type 0\np = λ X Y. (a : X) × (b : Y a) × Y a\n\n\
         l : (X : Type 0) → X → X\nl = λ X x. let y : X = x in y\n\n\
         good : (A : Type 0) (a b : A) (p : Path A a b) → Path A a b\ngood = λ A a b p. ⟨i⟩ hcom 0 1 A [i = 0 ↦ _. a | i = 1 ↦ z. p @ z] a\n\n\
         w : Type 1\nw = {binders}({chain}(z : Type 0) → z → x0) → Type 0\n\n\
         r : Type 1\nr = {binders}(a : Type 0) × (b : Type 0) × ({chain}b)\n"
    ))
    .unwrap();
    let ts = s.globals().terms();
    for forward in [true, false] {
        let (mut memo, mut nodes) = (crate::print::FreeIndices::default(), Vec::new());
        for name in ["A", "f", "p", "l", "good", "w", "r"] {
            let d = s.globals().lookup(name).expect("declared");
            let def = s.globals().def(d).expect("a definition");
            let mut work = vec![def.ty, def.body.term().expect("a body")];
            while let Some(t) = work.pop() {
                nodes.push(t);
                work.extend(ts.children_under(t).into_iter().map(|c| c.0));
            }
        }
        if !forward {
            nodes.reverse();
        }
        assert!(nodes.len() > 20, "{}", nodes.len());
        let mut occurs = crate::print::Occurs::default();
        for t in nodes {
            let walk = crate::print::free_indices(ts, t).0;
            for i in 0..42 {
                assert_eq!(occurs.ask(ts, t, i), walk.contains(&i), "{i} in {t:?}");
            }
            // (a memory that is new has met no node twice)
            for memo in [&mut memo, &mut Default::default()] {
                let nearest = memo.mentions_the_nearest(ts, t);
                assert_eq!(nearest, walk.contains(&0), "0 in {t:?}");
            }
            for wanted in [0, 1, 2, 3, 20, 39, 40, 41, u32::MAX] {
                let below = |free: &std::collections::BTreeSet<u32>| -> Vec<u32> {
                    free.iter().copied().filter(|&i| i < wanted).collect()
                };
                assert_eq!(
                    below(&memo.of(ts, t, wanted).0),
                    below(&walk),
                    "{t:?} below {wanted}"
                );
            }
            let past = walk.last().map_or(0, |last| last + 1);
            assert_eq!(memo.past(ts, t).0, past, "{t:?}");
        }
    }
}

/// A tower of pairs that nest on the left, `((… × C) × C) × C`, is walked once too: each level is a chain of its own.
#[test]
fn a_tower_of_pairs_on_the_left_is_walked_once() {
    let walked = |n: usize| {
        let tower = (0..n).fold("Type 0".to_string(), |t, _| format!("({t}) × Type 0"));
        nodes_walked_to_print(&format!("tower : Type 1\ntower = {tower}\n"), "tower")
    };
    let (small, large) = antt_terms::with_large_stack(move |_| (walked(100), walked(800)));
    assert!(
        small > 0 && large <= small * 10,
        "800 levels: {large} nodes walked; 100 levels: {small}; wanted more than none, and about eight times as many"
    );
}

/// What `antt print FILE NAME` goes by. One declaration's items are its own, the items named after it that it mentions, and the proposition
/// symbols that those mention; all that it rests on is everything that it mentions, at any remove, each after what it mentions, so that the text
/// checks by itself. This fails if an item is listed twice or before one that it mentions, if the built-in prelude is listed, or if a
/// sealed constant or a symbol is printed as something else.
#[test]
fn the_items_of_one_declaration_and_all_that_they_rest_on() {
    use crate::session::{
        items_named, print_items, with_what_is_named_after_it, with_what_they_mention,
    };
    let text = "\
data B : Type 0 where
  t : B
  f : B

unused : B
unused = t

symbol \"@{g}\" ≤ ⊤

\"g.@where.h\" : B → B
\"g.@where.h\" = λ b. b

\"g.@unfolding\" : B → B
\"g.@unfolding\" = λ b. \"g.@where.h\" b

sealed g : Sub (B → B) [Υ \"@{g}\" ↦ \"g.@unfolding\"]

gh : Equiv {0} B B → B
gh = λ e. g t
";
    let session = load(text).expect("it is admitted");
    let (g, stack) = (session.globals(), StackBudget::UNLIMITED);
    let names = |items: &[antt_terms::globals::ItemRef]| -> Vec<String> {
        let name = |&i| crate::session::item_name(g, i).expect("held").to_string();
        items.iter().map(name).collect()
    };
    let one = |name: &str| match items_named(g, name)[..] {
        [item] => item,
        _ => panic!("{name} names one item"),
    };
    let sealed = one("g");
    let own = with_what_is_named_after_it(g, sealed, &|_| None);
    assert_eq!(names(&own), ["@{g}", "g.@where.h", "g.@unfolding", "g"]);
    let printed = print_items(g, &own, stack).expect("it is printed");
    assert_eq!(
        printed,
        text[text.find("symbol").unwrap()..text.find("gh :").unwrap()]
    );
    // (`gh` is not named after `g`, and `g.@where.h` is not named after `gh`)
    let user = one("gh");
    assert_eq!(
        names(&with_what_is_named_after_it(g, user, &|_| None)),
        ["gh"]
    );
    let all = with_what_they_mention(g, &[user], &|_| true, &|_| None);
    assert_eq!(
        names(&all),
        ["B", "@{g}", "g.@where.h", "g.@unfolding", "g", "gh"]
    );
    let alone = print_items(g, &all, stack).expect("it is printed");
    let again = load(&alone).unwrap_or_else(|e| panic!("{alone}: {e}"));
    assert_eq!(again.print_all(stack).expect("it is printed"), alone);
    // what is built in is left out of what an item rests on, and is listed where it is itself asked for
    assert_eq!(
        names(&with_what_is_named_after_it(g, one("Prim.Equiv"), &|_| {
            None
        })),
        ["Prim.Equiv"]
    );
    // a data type by either of its sorts or by a constructor, a record; each data type that has a constructor of a shared name; nothing
    // under an unknown name
    let more = load("data E | O : Type 0 where\n  z : E\n  c : O\n\ndata D : Type 0 where\n  c : D\n\nrecord R : Type 0 where\n")
        .expect("admitted");
    let found = |name| items_named(more.globals(), name);
    assert!(found("E").len() == 1 && found("E") == found("O") && found("E") == found("z"));
    assert_eq!(found("c"), [found("E"), found("D")].concat());
    assert!(found("R").len() == 1 && found("nothing").is_empty());
}

/// A name reads back as the segments that it was printed from, so no two lists of segments have one print.
#[test]
fn a_name_reads_back_as_its_segments() {
    use crate::names::Made::*;
    use crate::names::{Made, Segment, segments};
    // (a new case does not compile until it stands here, and below)
    let _ = |made: Made<'_>| match made {
        Shared(_) | Call(_) | Form(_) | Passing(_) | Again(_) | Symbol(_) => (),
        Where | Unfolding | Abbrev | Generated | Belows | Eliminator | Clauses => (),
    };
    let numbered =
        [0, 1, 12, u32::MAX].map(|k| [Shared(k), Call(k), Form(k), Passing(k), Again(k)]);
    let words = [
        Where, Unfolding, Abbrev, Generated, Belows, Eliminator, Clauses,
    ];
    let users = "f 3 03 where unfolding unfold-1 elim -1 ◌+◌ x' [ ]".split(' ');
    let inner: Vec<Segment<'_>> = (numbered.concat().into_iter().chain(words))
        .map(Segment::Made)
        .chain(users.map(Segment::User))
        .collect();
    let symbols = ["f", "even,odd", "h.@generated", "3,a.@generated,where"];
    let last = || (inner.iter().copied()).chain(symbols.map(|it| Segment::Made(Symbol(it))));
    let mut names: Vec<Vec<Segment<'_>>> = last().map(|it| vec![it]).collect();
    let mut longest = 0..names.len();
    for _ in 0..2 {
        let from = names.len();
        for k in longest {
            let longer = inner.iter().map(|it| [&[*it][..], &names[k]].concat());
            names.extend(longer.collect::<Vec<_>>());
        }
        longest = from..names.len();
    }
    let mut prints = std::collections::BTreeSet::new();
    for name in &names {
        let printed: Vec<String> = name.iter().map(Segment::to_string).collect();
        let printed = printed.join(".");
        assert!(segments(&printed).eq(name.iter().copied()), "{printed}");
        assert!(segments(&printed).rev().eq(name.iter().copied().rev()));
        if let [_, .., Segment::Made(made)] = name[..] {
            let above = made.above(&printed).expect("it ends so");
            assert_eq!(made.below(above), printed);
        }
        assert!(prints.insert(printed));
    }
    // (a core file's name may be any string: what only looks as if antt made it is the user's)
    let others = "@ @03 @4294967296 @-3 @3x @unfold @unfold- @unfold1 @where1 @other a@3 @3@1 @{a {a} a@{b} @{a}b";
    for text in others.split(' ').chain([""]) {
        assert!(segments(text).eq([Segment::User(text)]), "{text}");
    }
}

/// An item's terms are a graph, and a text is a tree. An item that is small only as a graph is not printed, and the refusal names it and
/// comes at once. This fails if the count walks the tree, or if the bound is not applied.
#[test]
fn an_item_that_is_too_large_as_a_tree_is_not_printed() {
    use antt_terms::syntax::Tm;
    let g = antt_terms::Globals::on(StackBudget::UNLIMITED);
    let ts = g.terms();
    let mut ladder = ts.add(Tm::I0);
    for _ in 0..200 {
        ladder = ts.add(Tm::CofEq(ladder, ladder));
    }
    assert_eq!(crate::session::nodes_as_a_tree(ts, &[ladder]), u64::MAX);
    let three = ts.add(Tm::CofEq(ts.add(Tm::I0), ts.add(Tm::I1)));
    assert_eq!(crate::session::nodes_as_a_tree(ts, &[three, three]), 6);
    let session = load(CHURCH).expect("it is admitted");
    let g = session.globals();
    let five = crate::session::items_named(g, "five")[0];
    let within =
        |most| crate::session::print_items_of_at_most(g, &[five], StackBudget::UNLIMITED, most);
    assert!(within(100).is_ok());
    let refused = within(10).expect_err("it has more nodes");
    assert_eq!(refused.kind, ErrorKind::ResourceLimit);
    assert!(
        refused.message.starts_with("`five` was not printed: "),
        "{}",
        refused.message
    );
}

/// A refusal that shows `λ x. body`.
fn showing_a_function(
    g: &antt_terms::Globals,
    body: antt_terms::syntax::TmId,
) -> antt_terms::Error {
    let ts = g.terms();
    let term = ts.add(antt_terms::syntax::Tm::Lam(ts.name("x"), body));
    let shown = g.shown(term, Vec::new(), Vec::new());
    antt_terms::Error::new(ErrorKind::ExpectedFunction, "").worded(vec![shown], None)
}

/// A term that a refusal shows is printed for so many bytes and no more ([`crate::print::SHOWN_BYTES`]), and the cut is marked. With `t₀ = Type 0`
/// and `tₖ₊₁ = tₖ → tₖ`, t₆₄ has 2⁶⁴ leaves: this ends only if neither the printer nor its passes before the first byte walk the tree.
#[test]
fn a_refusal_prints_a_shared_term_within_a_cap() {
    use antt_terms::syntax::Tm;
    let g = antt_terms::Globals::on(StackBudget::UNLIMITED);
    let ts = g.terms();
    let type0 = ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(0))));
    let t64 = (0..64).fold(type0, |t, _| ts.add(Tm::Pi(ts.name("_"), t, t)));
    let said = crate::refusal::words(&showing_a_function(&g, t64), g.showing());
    assert!(said.contains(crate::print::CUT_MARKER), "{said}");
    let most = crate::print::SHOWN_BYTES + 200;
    assert!(said.len() < most, "{} bytes", said.len());
}

/// A refusal stands whether or not what it shows can be printed: it keeps its kind, and the term reads [`crate::session::TOO_DEEP`]. Here it
/// is received at most 32 KiB above the end of the stack budget, and the term is a nest that the printer cannot follow on that.
#[test]
fn a_refusal_too_deep_to_print_keeps_its_kind() {
    use antt_terms::syntax::Tm;
    /// `then`, run `frames` frames of 4 KiB further down the stack.
    fn down<R>(frames: usize, then: &mut dyn FnMut() -> R) -> R {
        let pad = std::hint::black_box([0u8; 4096]);
        let r = match frames {
            0 => then(),
            _ => down(frames - 1, then),
        };
        std::hint::black_box(pad);
        r
    }
    let small = StackBudget::at_thread_entry(2 * StackBudget::MARGIN);
    let to_the_end = (1..).find(|&n| down(n, &mut || small.exhausted()));
    let to_the_end = to_the_end.expect("the budget ends");
    let g = antt_terms::Globals::on(small);
    let ts = g.terms();
    let type0 = ts.add(Tm::Type(ts.level(antt_terms::level::Level::constant(0))));
    let nest = (0..2_000).fold(type0, |t, _| ts.add(Tm::App(type0, t)));
    let refused = showing_a_function(&g, nest);
    let refusal = down(to_the_end - 8, &mut || {
        crate::refusal::Refusal::of(refused.clone(), g.showing())
    });
    assert_eq!(refusal.kind, ErrorKind::ExpectedFunction);
    assert_eq!(refusal.message, crate::session::TOO_DEEP);
}
