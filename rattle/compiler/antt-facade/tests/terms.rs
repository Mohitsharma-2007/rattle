// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What each form of generated term means, and what a snippet sees around it.

use antt_facade::Error;
use antt_facade::Fields;
use antt_facade::Files;
use antt_facade::Level;
use antt_facade::Module;
use antt_facade::Path;
use antt_facade::Project;
use antt_facade::Term;

const PRELUDE: &str = "pub from Prim.Native.Nat use ℕ, ◌+◌\n";

const HELPERS: &str = "from Prim.Native.Nat use ℕ, ◌+◌
pub from Prim use search as find

pub data Shape : Type 0 where
  point : Shape
  sides : ℕ → ℕ → Shape

pub record Setting : Type 0 where
  pub limit : ℕ

abbrev pub seven : ℕ
seven = 7

hidden : ℕ
hidden = 8

abbrev pub same : ℕ → ℕ
same a = a

abbrev pub first : ℕ × ℕ → ℕ
first pair = pair.0

abbrev pub both : ℕ → ℕ → record { a : ℕ; b : ℕ }
both a b = record { a = a; b = b }

abbrev pub a_of : record { a : ℕ; b : ℕ } → ℕ
a_of it = it.a

abbrev pub at : (ℕ → ℕ) → ℕ → ℕ
at function a = function a

abbrev pub at_sides : (Shape → ℕ) → ℕ → ℕ → ℕ
at_sides function a b = function (sides a b)

abbrev pub at_point : (Shape → ℕ) → ℕ
at_point function = function point

abbrev pub after : Type 0 → ℕ → ℕ
after _ a = a

abbrev pub setting : ℕ → Setting
setting a = record { limit = a }

abbrev pub limit : ⦃it : Setting⦄ → ℕ
limit ⦃it⦄ = it.limit

abbrev pub OfNumber : ℕ → Type 0
OfNumber _ = Unit

abbrev pub OfShape : Shape → Type 0
OfShape _ = Unit
";

/// The value of the variable `given`, which is bound around each term that is computed.
const GIVEN: u128 = 100;

const USER_FILE: u32 = 3;
const SNIPPET: u32 = 7;
const LATER_SNIPPET: u32 = 8;
const IMPORT: u32 = 9;

fn path(name: &str) -> Path {
    let mut path = Path::default();
    name.split('.').for_each(|part| path.push(part));
    path
}

fn helper(item: &str) -> Term {
    Term::global(path("Helpers"), item)
}

fn natural() -> Term {
    Term::global(path("Prelude"), "ℕ")
}

fn call<const N: usize>(function: &str, arguments: [Term; N]) -> Term {
    arguments.into_iter().fold(helper(function), Term::apply)
}

fn plus(a: Term, b: Term) -> Term {
    let plus = Term::global(path("Prelude"), "◌+◌");
    Term::apply(Term::apply(plus, a), b)
}

/// A `let` has no type, so its value is a call, which has one.
fn let_number(name: &str, value: u128, body: Term) -> Term {
    Term::let_in(name, call("same", [Term::Number(value)]), body)
}

fn snippet(text: &str) -> Term {
    Term::snippet(text, 0, SNIPPET, "")
}

fn fields<const N: usize>(list: [(&str, Term); N]) -> Fields {
    let mut fields = Fields::default();
    list.into_iter()
        .for_each(|(name, term)| fields.push(name, term));
    fields
}

/// Checks the module as `Own`, and a file above it.
fn check(mut module: Module, file: &str) -> Result<(), Error> {
    let library = |text: &str, location_id| {
        let mut files = Files::default();
        files.add("Lib.antt", text, location_id);
        files
    };
    module.open(path("Prelude"));

    let mut project = Project::default();
    project.add_files(&path("Prelude"), library(PRELUDE, 1));
    project.add_files(&path("Helpers"), library(HELPERS, 2));
    project.add_module(&path("Own"), module);
    project.add_files(&path("User"), library(file, USER_FILE));

    let (process, thread) = (std::process::id(), std::thread::current().id());
    let cache = std::env::temp_dir().join(format!("antt-terms-{process}-{thread:?}"));
    let report = antt_facade::check(project, cache.to_str().unwrap(), 2);
    if report.is_accepted() {
        return Ok(());
    }
    Err(report.error(0))
}

/// Checks that the term computes to `value`.
fn check_value(term: Term, value: u128) -> Result<(), Error> {
    let mut module = Module::default();
    let ty = Term::pi("given", natural(), natural());
    module.define("it", ty, Term::lambda("given", term), false, 0);

    let claim = format!("holds : Id ℕ (it {GIVEN}) {value}\nholds = refl\n");
    check(module, &format!("from Own use it\nfrom Prelude use ℕ\n{claim}"))
}

#[track_caller]
fn assert_value(term: Term, value: u128) {
    check_value(term, value).unwrap();
}

#[track_caller]
fn assert_refused(result: Result<(), Error>, at: u32, words: &str) {
    let error = result.unwrap_err();
    assert!(error.message().contains(words), "{error:?}");
    assert_eq!(error.location_id(), at, "{error:?}");
}

#[test]
fn a_wrong_value_is_refused() {
    assert_value(Term::Local(0), GIVEN);
    let result = check_value(Term::Local(0), GIVEN + 1);
    assert_refused(result, USER_FILE, "expected type");
}

#[test]
fn a_number_has_two_halves() {
    assert_value(Term::number(1, 2), (1 << 64) + 2);
    assert_value(Term::number(u64::MAX, u64::MAX), u128::MAX);
}

#[test]
fn a_level_has_a_number() {
    let mut logic = Level::default();
    logic.raise_to_logic(0);

    assert_value(Term::LevelNumber(logic), 0);
    assert_value(Term::LevelNumber(Level::number(0)), 1);
    assert_value(Term::LevelNumber(Level::number(2)), 3);
}

#[test]
fn a_pair_keeps_its_order() {
    let pair = Term::pair(Term::Number(1), Term::Number(2));
    assert_value(call("first", [pair]), 1);
}

#[test]
fn a_field_is_found_by_its_name() {
    let record = Term::Record(fields([("b", Term::Number(2)), ("a", Term::Number(1))]));
    assert_value(call("a_of", [record]), 1);

    let both = || call("both", [Term::Number(1), Term::Number(2)]);
    assert_value(Term::project(both(), "a"), 1);
    assert_value(Term::project(both(), "b"), 2);
}

#[test]
fn a_fallback_stands_only_for_a_missing_item() {
    let or_two = |first| Term::or_else(first, Term::Number(2));

    assert_value(or_two(helper("seven")), 7);
    assert_value(or_two(call("same", [Term::Number(1)])), 1);
    assert_value(or_two(Term::Number(1)), 1);

    assert_value(or_two(helper("missing")), 2);
    assert_value(or_two(helper("hidden")), 2);
    assert_value(or_two(call("missing", [Term::Number(1)])), 2);
}

#[test]
fn a_variable_is_found_by_either_number_or_by_its_name() {
    let nested = |term| let_number("x", 1, let_number("_", 2, let_number("x", 3, term)));

    for (number, value) in [GIVEN, 1, 2, 3].into_iter().enumerate() {
        assert_value(nested(Term::Local(number)), value);
        assert_value(nested(Term::Innermost(3 - number)), value);
    }
    assert_value(nested(Term::variable("x")), 3);
    assert_value(nested(snippet("x + given")), 3 + GIVEN);

    for unbound in [Term::Local(4), Term::Innermost(4), Term::variable("y")] {
        assert_refused(check_value(nested(unbound), 0), 0, "isn't bound");
    }
}

#[test]
fn an_instance_is_found_in_the_body_of_its_let() {
    let setting = |limit| call("setting", [Term::Number(limit)]);
    assert_value(Term::let_instance(setting(5), helper("limit")), 5);

    let limit = Term::project(Term::Innermost(0), "limit");
    assert_value(Term::let_instance(setting(6), limit), 6);
}

fn by_cases(point: Term, sides: Term) -> Term {
    let sides = Term::lambda("a", Term::lambda("b", sides));
    let cases = fields([("sides", sides), ("point", point)]);
    Term::cases(path("Helpers"), cases)
}

#[test]
fn a_case_binds_only_its_own_variables() {
    let cases = || by_cases(Term::Innermost(0), Term::Innermost(1));

    let (a, b) = (Term::Number(1), Term::Number(2));
    assert_value(call("at_sides", [cases(), a, b]), 1);
    assert_value(call("at_point", [cases()]), GIVEN);
}

#[test]
fn a_later_type_sees_the_binders_of_a_function_type_and_a_telescope() {
    let shape = || helper("Shape");
    let of_shape = || call("OfShape", [Term::Innermost(0)]);
    let of_number = || call("OfNumber", [Term::Innermost(0)]);
    let is_a_type = |ty| check_value(call("after", [ty, Term::Number(0)]), 0);

    is_a_type(Term::pi("a", shape(), of_shape())).unwrap();
    is_a_type(Term::Telescope(fields([("a", shape()), ("b", of_shape())]))).unwrap();

    // Here the innermost variable is still `given`.
    is_a_type(Term::RecordType(fields([("a", shape()), ("b", of_number())]))).unwrap();
}

#[test]
fn a_binder_ends_with_its_term() {
    let one = || Term::Number(1);
    let setting = call("setting", [one()]);
    let numbers = [
        let_number("x", 1, Term::Innermost(0)),
        Term::let_instance(setting, helper("limit")),
        call("at", [Term::lambda("x", Term::Innermost(0)), one()]),
        call("at_point", [by_cases(one(), one())]),
    ];
    for number in numbers {
        assert_value(plus(number, Term::Innermost(0)), 1 + GIVEN);
    }

    let two_fields = || fields([("a", natural()), ("b", natural())]);
    let types = [
        Term::pi("x", natural(), natural()),
        Term::Telescope(two_fields()),
        Term::RecordType(two_fields()),
    ];
    for ty in types {
        assert_value(call("after", [ty, Term::Innermost(0)]), GIVEN);
    }
}

/// A module with two definitions of this type. The second cites the first, so it is read later.
fn in_turn(ty: fn() -> Term, first: Term, second: Term) -> Module {
    let mut module = Module::default();
    module.define("first", ty(), first, false, 0);

    let cited = Term::global(path("Own"), "first");
    module.define("second", ty(), Term::let_in("_", cited, second), false, 0);
    module
}

#[test]
fn an_import_serves_only_its_snippet() {
    let check_twice = |text, served: &[u32], import: fn(&mut Module, u32)| {
        let later = Term::snippet(text, 0, LATER_SNIPPET, "");
        let mut module = in_turn(natural, snippet(text), later);
        served.iter().for_each(|id| import(&mut module, *id));
        check(module, "")
    };
    let item = |module: &mut Module, id| module.import_line(id, "from Helpers use seven", "", IMPORT);
    let whole = |module: &mut Module, id| module.import_line(id, "use Helpers as h", "", IMPORT);

    for (text, import) in [("seven", item as fn(&mut Module, u32)), ("h.seven", whole)] {
        check_twice(text, &[SNIPPET, LATER_SNIPPET], import).unwrap();
        let result = check_twice(text, &[SNIPPET], import);
        assert_refused(result, LATER_SNIPPET, "in scope");
        let result = check_twice(text, &[LATER_SNIPPET], import);
        assert_refused(result, SNIPPET, "in scope");
    }
}

#[test]
fn neither_a_private_item_nor_a_renamed_tactic_is_imported() {
    for item in ["hidden", "find"] {
        let mut module = Module::default();
        module.define("it", natural(), snippet(item), false, 0);
        module.import_line(SNIPPET, &format!("from Helpers use {item}"), "", IMPORT);
        assert_refused(check(module, ""), IMPORT, "doesn't export");
    }
}

#[test]
fn a_name_for_the_level_serves_only_its_snippet() {
    let with_name = |later| {
        let first = Term::snippet("Type l", 0, SNIPPET, "l");
        let second = Term::snippet("Type l", 0, LATER_SNIPPET, later);
        let mut module = in_turn(|| Term::UniverseAboveLevel(1), first, second);
        module.take_level();
        check(module, "")
    };

    with_name("l").unwrap();
    assert_refused(with_name(""), LATER_SNIPPET, "not a level parameter");
}

#[test]
fn a_macros_variable_is_refused_in_a_pattern() {
    let matching = |pattern: &str| {
        let text = format!("elim $n [ {pattern} ↦ 0 | _ ↦ 1 ]");
        let mut module = Module::default();
        module.use_module(path("Prim.Native.Nat"));
        let body = let_number("$n", 1, snippet(&text));
        module.define("it", natural(), body, false, 0);
        check(module, "")
    };

    matching("Nat.suc _").unwrap();
    assert_refused(matching("Nat.suc $n"), SNIPPET, "match anything");
}

#[test]
fn a_macros_variable_is_refused_where_a_value_is_taken_apart() {
    let checked = |text: &str| {
        let mut module = Module::default();
        module.use_module(path("Prim.Native.Nat"));
        module.define("it", natural(), let_number("$n", 1, snippet(text)), false, 0);
        check(module, "")
    };
    let in_do = |statement: &str| {
        format!(
            "let ◌>>=◌ : ℕ × ℕ → (ℕ × ℕ → ℕ) → ℕ = λ pair next. next pair in do
  {statement}
  $n"
        )
    };

    // A use of the variable is no pattern, and a binder that is only its name shadows it openly.
    for text in [
        "let (a , b) : ℕ × ℕ = ($n , 3) in a",
        "let f : Id ℕ $n $n × ℕ → ℕ = λ ((a , b) : Id ℕ $n $n × ℕ). b in $n",
        "let $n : ℕ = 2 in $n",
        "let f : ℕ → ℕ = λ $n. $n in f 2",
    ] {
        checked(text).unwrap();
    }
    checked(&in_do("(a , b) ← ($n , 3)")).unwrap();

    for text in [
        "let ($n , a) : ℕ × ℕ = (2 , 3) in $n",
        "let ((a , $n) , b) : (ℕ × ℕ) × ℕ = ((2 , 3) , 4) in $n",
        "let record { x = $n } : record { x : ℕ } = record { x = 2 } in $n",
        "let f : ℕ × ℕ → ℕ = λ ($n , a). $n in f (2 , 3)",
        "let f : ℕ × ℕ → ℕ = λ (($n , a) : ℕ × ℕ). $n in f (2 , 3)",
        "let f : record { x : ℕ } → ℕ = λ record { x = $n }. $n in f (record { x = 2 })",
        "let f : record { x : ℕ } → ℕ = λ (record { x = $n } : record { x : ℕ }). $n in 2",
        &in_do("($n , a) ← (2 , 3)"),
        &in_do("let ($n , a) : ℕ × ℕ = (2 , 3)"),
    ] {
        let error = checked(text).expect_err(text);
        assert!(error.message().contains("match anything"), "{text}: {error:?}");
        assert_eq!(error.location_id(), SNIPPET, "{text}: {error:?}");
    }
}

#[test]
fn a_snippets_lines_line_up_with_its_column() {
    for column in [0, 8] {
        // The second statement is below the first, in the author's file.
        let indent = " ".repeat(column + "do ".len());
        let text = format!("do let a = given\n{indent}a + a");
        assert_value(Term::snippet(&text, column, SNIPPET, ""), 2 * GIVEN);
    }
}
