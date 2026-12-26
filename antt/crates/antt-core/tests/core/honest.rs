// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Texts and files that a check could have left.

use super::*;
use antt_text::session::{print_items, with_what_they_mention};

const TWO: &str =
    "data \"l.A.Two\" : Type 0 where\n  \"l.A.a\" : \"l.A.Two\"\n  \"l.A.b\" : \"l.A.Two\"\n";

/// Whoever reads those texts trusts the printer, as for `--show`, and not the parser.
#[test]
fn the_built_in_texts_are_the_print_of_what_the_kernel_holds() {
    let printed = antt_terms::with_large_stack(|stack| {
        let g = session(Written::OverTheBuiltIn, stack);
        let all = g
            .item_refs()
            .filter(|it| !matches!(*it, ItemRef::Def(d) if g.is_prelude(d)));
        let all = with_what_they_mention(&g, &Vec::from_iter(all), &|_| true, &|_| None);
        print_items(&g, &all, stack).expect("it is printed")
    });
    let natives = antt_native::ALL.iter().filter(|it| it.scalar().is_some());
    let texts = [built_in::PRIM]
        .into_iter()
        .chain(natives.flat_map(|it| built_in::texts_of(*it)));
    let lines = texts
        .flat_map(str::lines)
        .filter(|it| !it.starts_with("--"));
    assert!((lines.flat_map(str::split_whitespace)).eq(printed.split_whitespace()));
}

/// The arguments are equal after many steps, and the calls are dear to compute: the run that gives that comparison up is not the last.
#[test]
fn a_long_comparison_that_holds_is_made_in_the_second_run() {
    let nat = "\"Prim.Native.Nat.ℕ\"";
    let text = format!(
        "data U : Type 0 where\n  z : U\n  s : U → U\n\n\
         un : {nat} → U\nun = λ n. elim {nat} {{0}} (λ _. U) z (λ _ h. s h) n\n\n\
         un2 : {nat} → U\nun2 = λ n. elim {nat} {{0}} (λ _. U) z (λ _ h. s (s h)) n\n\n\
         double : U → U\ndouble = λ n. elim U {{0}} (λ _. U) z (λ _ h. s (s h)) n\n\n\
         exp : U → U\nexp = λ n. elim U {{0}} (λ _. U) (s z) (λ _ h. double h) n\n\n\
         t : (P : U → Type 0) → P (exp (un2 (\\nat 10000))) → P (exp (un (\\nat 20000)))\nt = λ P k. k\n"
    );
    let dir = Scratch::new("second-run");
    let args = ["--allow-native-ext", "nat", "--memory-limit", "64MiB"];
    ends(
        &[&args[..], &[&dir.put("t.core.antt", text)]].concat(),
        0,
        &["passed"],
    );
}

/// The built-in texts are the elaborator's work, so under other names they serve as a library that it made.
#[test]
fn a_library_is_checked_again_and_a_theorem_is_shown() {
    let dir = Scratch::new("lib");
    let renamed = |text: &str| text.replace("\"Prim.", "\"Q.");
    let prim = renamed(built_in::PRIM);
    let nat = renamed(&String::from_iter(built_in::texts_of(antt_native::ALL[0])));
    let files = dir.checked("c", &[["Q", &prim, ""], ["Q.Native.Nat", &nat, ""]]);
    let text = dir.put("t.core.antt", prim + "\n" + &nat);
    let (axioms, shown) = ("Q.Axiom.lem,Q.Axiom.ac", "Q.Native.Nat.add.suc");
    let words = [
        "\"Q.Native.Nat.add.suc\" : (",
        "data \"Q.Native.Nat.ℕ\"",
        "axioms: none",
    ];
    for (jobs, input) in [("1", &files), ("3", &files), ("1", &text), ("3", &text)] {
        let args = ["-j", jobs, "--allow-axioms", axioms, "--show", shown, input];
        ends(&args, 0, &words);
        ends(&[&["--kernel", "new"], &args[..]].concat(), 0, &words);
        ends(&[input], 1, &["\"Q.Axiom.ac\", \"Q.Axiom.lem\""]);
    }
    ends(&["--step-limit", "50", &files], 3, &["--step-limit"]);
    assert!(
        !core(&["--step-limit", "50", &files])
            .1
            .contains("built in:")
    );
    let args = ["--allow-axioms", axioms, "--show", "Q.no", &files];
    ends(&args, 1, &["no definition named"]);
}

#[test]
fn native_code_answers_only_where_it_is_enabled() {
    let dir = Scratch::new("native");
    let text = r#"data "l.A.Is" : "Prim.Native.Nat.ℕ" → Type 0 where
  "l.A.it" : "l.A.Is" (\nat 1000000000000)

"l.A.big" : "l.A.Is" ("Prim.Native.Nat.◌*◌" (\nat 1000000) (\nat 1000000))
"l.A.big" = "l.A.it"
"#;
    let words = [
        "native code: 2\n",
        "native code: 2;",
        "enabled: nat;",
        "-- built in",
        "\\nat 1000000000000",
    ];
    let files = dir.checked("c", &[["l.A", text, ""]]);
    for input in [&files, &dir.put("t.core.antt", text)] {
        let args = ["--allow-native-ext", "nat", "--show", "l.A.big", input];
        ends(&args, 0, &words);
        ends(&[input], 1, &["--allow-native-ext"]);
        ends(&["--allow-native-ext", "none", input], 2, &["none"]);
    }
    let wrong = dir.checked("w", &[["l.A", &text.replace("*", "+"), ""]]);
    ends(&["--allow-native-ext", "nat", &wrong], 1, &["l.A.big"]);
}

#[test]
fn an_axiom_is_printed_and_must_be_allowed() {
    let dir = Scratch::new("axiom");
    let own = format!(
        "{TWO}\naxiom \"l.A.any\" : \"l.A.Two\"\n\n\"l.A.t\" : \"l.A.Two\"\n\"l.A.t\" = \"l.A.any\"\n"
    );
    let into = dir.checked("own", &[["l.A", &own, ""]]);
    let printed = "axiom \"l.A.any\" : \"l.A.Two\"";
    ends(&[&into], 1, &[printed, "does not name them: \"l.A.any\""]);
    let args = ["--allow-axioms", "l.A.any", "--show", "l.A.t", &into];
    ends(&args, 0, &[printed, "axioms: \"l.A.any\""]);
    // (a built-in axiom counts only where something rests on it)
    let plain = dir.checked("plain", &[["l.A", TWO, ""]]);
    assert!(!core(&[&plain]).1.contains("no proof"));
    ends(
        &["--show", "Prim.Axiom.lem", &plain],
        1,
        &["Prim.Axiom.lem"],
    );
}

#[test]
fn a_built_in_axiom_counts_at_any_depth() {
    let dir = Scratch::new("lem");
    for (name, of, at) in [("lem", "Lem", "0"), ("resize", "PropResizing", "0, 0")] {
        let text = format!(
            "\"A.t\" : \"Prim.Axiom.{of}\" {{{at}}}\n\"A.t\" = \"Prim.Axiom.{name}\" {{{at}}}\n"
        );
        let into = dir.checked(name, &[["A", &text, ""]]);
        ends(&[&into], 1, &["does not name them: \"Prim.Axiom.lem\"\n"]);
        ends(&["--allow-axioms", "Prim.Axiom.lem", &into], 0, &[]);
    }
}

#[test]
fn each_limit_ends_with_3() {
    let dir = Scratch::new("limits");
    let deep = format!("u : Type 1\nu = {}Type 0\n", "(".repeat(4_000_000));
    ends(&[&dir.put("deep.core.antt", deep)], 3, &[]);
    let wide = (0..20_000).map(|k| format!("a{k} : (x : Type 0) → x → x"));
    let wide = format!("u : Type 1\nu = {{{}}}\n", Vec::from_iter(wide).join("; "));
    let wide = dir.put("wide.core.antt", wide);
    ends(&[&wide], 0, &[]);
    ends(&["--memory-limit", "1MiB", &wide], 3, &[]);
    ends(&["--arena-nodes", "65536", &wide], 3, &["--arena-nodes"]);
    ends(
        &["--process-memory", "1MiB", &wide],
        3,
        &["--process-memory"],
    );
}

#[test]
fn a_stop_for_memory_names_what_was_being_checked() {
    let (nat, add) = ("\"Prim.Native.Nat.ℕ\"", "\"Prim.Native.Nat.◌+◌\"");
    let deep =
        format!("elim {nat} {{0}} (λ _. {nat}) (\\nat 0) (λ n r. {add} r n) (\\nat 90000000)");
    let text = format!("q : (P : {nat} → Type 0) → P ({deep}) → P (\\nat 0)\nq = λ P y. y\n");
    let dir = Scratch::new("busy");
    let text = dir.put("t.core.antt", text);
    for kernel in kernels() {
        let limits = ["--step-limit", "900000000", "--process-memory", "256MiB"];
        let args = ["--allow-native-ext", "nat", "--kernel", kernel, &text];
        ends(
            &[&limits[..], &args].concat(),
            3,
            &["It was checking `q` (for "],
        );
    }
}

#[test]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    ignore = "the proved kernel runs on Linux, macOS and Windows alone"
)]
fn the_stack_is_as_large_as_was_asked() {
    let (nat, add) = ("\"Prim.Native.Nat.ℕ\"", "\"Prim.Native.Nat.◌+◌\"");
    let deep = format!("elim {nat} {{0}} (λ _. {nat}) (\\nat 0) (λ n r. {add} r n) (\\nat 200000)");
    let text =
        format!("q : (P : {nat} → Type 0) → P ({deep}) → P (\\nat 19999900000)\nq = λ P y. y\n");
    let dir = Scratch::new("stack");
    let text = dir.put("t.core.antt", text);
    for (size, status) in [("64MiB", 3), ("2GiB", 0)] {
        let args = ["--allow-native-ext", "nat", "--stack-size", size, &text];
        ends(&args, status, &[]);
    }
}

#[test]
fn inputs_follow_those_that_they_use() {
    let dir = Scratch::new("order");
    let above = "\"l.B.t\" : \"l.A.Two\"\n\"l.B.t\" = \"l.A.a\"\n";
    // (a module that sorts first, and names what it uses in no line of its head)
    let first = "\"a.t\" : \"l.A.Two\"\n\"a.t\" = \"l.B.t\"\n";
    let import = "--@ import l.A - -\n";
    let into = dir.checked(
        "all",
        &[["l.A", TWO, ""], ["l.B", above, import], ["a", first, ""]],
    );
    ends(&[&into], 0, &["3 modules checked"]);
    let file = |m: &str| std::fs::read(format!("{into}/{m}.oantt")).expect("it is there");
    let low = dir.put("low.a", archive(&[("l.A.oantt/", &file("l.A"))]));
    dir.put("high/l.B.oantt", file("l.B"));
    let text = dir.put("t.core.antt", "u : \"l.A.Two\"\nu = \"l.B.t\"\n");
    let high = dir.at("high");
    ends(&[&low, &high, &text], 0, &["1 module checked"]);
    ends(
        &[&high, &low],
        1,
        &["give the input that declares it first"],
    );
    ends(
        &[&text, &low, &high],
        1,
        &["give the input that declares it first"],
    );
}

/// The two kernels count steps apart, so a limit between their counts shows which one ran.
#[test]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    ignore = "the proved kernel runs on Linux, macOS and Windows alone"
)]
fn the_kernel_that_was_asked_for_checks() {
    let dir = Scratch::new("kernel");
    let double = |n| format!("{}suc zero{}", "double (".repeat(n), ")".repeat(n));
    let text = format!(
        "data N : Type 0 where\n  zero : N\n  suc : N → N\n\n\
         double : N → N\ndouble = λ n. elim N {{0}} (λ _. N) zero (λ k ih. suc (suc ih)) n\n\n\
         none : N → N\nnone = λ n. elim N {{0}} (λ _. N) zero (λ k ih. ih) n\n\n\
         t : Path N (none ({})) zero\nt = ⟨_⟩ zero\n",
        double(17)
    );
    let text = dir.put("t.core.antt", text);
    let both = ["kernel: new\nkernel: proved\nchecked: 4 items"];
    ends(&["--kernel", "both", &text], 0, &both);
    for (kernel, status) in [("proved", 0), ("new", 3), ("both", 3)] {
        let args = ["--kernel", kernel, "--step-limit", "120000", &text];
        ends(&args, status, &[]);
    }
    ends(&["--step-limit", "120000", &text], 0, &[]);
}

#[test]
fn each_face_of_an_extension_type_must_be_able_to_hold() {
    let dir = Scratch::new("faces");
    for (faces, status) in [
        ("⊥ ↦ []", 1),
        ("i = 0 ↦ a | ⊥ ↦ []", 1),
        ("i = 0 ∨ 0 = 1 ↦ [i = 0 ↦ a | 0 = 1 ↦ []]", 0),
        ("0 = 1 ∨ i = 0 ↦ [0 = 1 ↦ [] | i = 0 ↦ a]", 0),
    ] {
        let text = format!("q : (A : Type 0) → A → Type 0\nq = λ A a. Ext (i. A) [{faces}]\n");
        let text = dir.put("t.core.antt", text);
        for kernel in kernels() {
            ends(&["--kernel", kernel, &text], status, &[]);
        }
    }
}

#[test]
fn a_composite_of_constructors_computes_at_a_field_that_is_a_function() {
    let filler = |to| format!("hcom 0 {to} (A → A) [k = 0 ↦ j. λ x. f j x] (λ x. f 0 x)");
    let (end, line) = (filler("1"), format!("(z. G ({}))", filler("z")));
    let text = format!(
        "axiom A : Type 0\n\naxiom G : (A → A) → Type 0\n\naxiom f : 𝕀 → A → A\n\naxiom g : (j : 𝕀) → G (λ x. f j x)\n\n\
         data D : Type 0 where\n  d : (h : A → A) → G h → D\n\n\
         q : (k : 𝕀) → (P : D → Type 0) → P (hcom 0 1 D [k = 0 ↦ j. d (λ x. f j x) (g j)] (d (λ x. f 0 x) (g 0))) \
         → P (d ({end}) (hcom 0 1 (G ({end})) [k = 0 ↦ j. coe j 1 {line} (g j)] (coe 0 1 {line} (g 0))))\n\
         q = λ (k : 𝕀). λ P y. y\n"
    );
    let dir = Scratch::new("field");
    let text = dir.put("t.core.antt", text);
    let args = ["--kernel", "both", "--allow-axioms", "A,G,f,g", &text];
    ends(&args, 0, &[]);
}

/// The first numeral has more successors than the stack could hold calls. The other chains differ only far down, or want η throughout.
#[test]
fn a_long_chain_of_constructors_is_compared_to_its_end() {
    let (nat, suc) = ("\"Prim.Native.Nat.ℕ\"", "\"Prim.Native.Nat.suc\"");
    let times = |ty: &str, step: &str, end: &str, n| {
        format!("(elim {nat} {{0}} (λ _. {ty}) {end} (λ _ r. {step}) (\\nat {n}))")
    };
    let twice = |n| times(nat, &format!("{suc} ({suc} r)"), "(\\nat 0)", n);
    let ones = times("L", "cons f r", "nil", 6001);
    let twos = |last| times("L", "cons (λ x. f x) (cons f r)", last, 3000);
    let dir = Scratch::new("chains");
    for (ty, a, b, status) in [
        (nat, twice(1_000_000), "(\\nat 2000000)", 0),
        (nat, twice(3000), "(\\nat 6001)", 1),
        (nat, twice(3000), "(\\nat 5999)", 1),
        ("L", twos("(cons f nil)"), &ones, 0),
        ("L", twos("(cons g nil)"), &ones, 1),
        ("L", twos("nil"), &ones, 1),
    ] {
        let text = format!(
            "data L : Type 0 where\n  nil : L\n  cons : ({nat} → {nat}) → L → L\n\n\
             q : (f g : {nat} → {nat}) → (P : {ty} → Type 0) → P {a} → P {b}\nq = λ f g P y. y\n"
        );
        let text = dir.put("t.core.antt", text);
        for kernel in kernels() {
            let args = ["--kernel", kernel, "--allow-native-ext", "nat", &text];
            ends(&args, status, &[]);
        }
    }
}

/// Each list has a different number of elements before the shared tail.
/// The proved kernel's step limit is too low to walk the tail once for each list.
#[test]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    ignore = "the proved kernel runs on Linux, macOS and Windows alone"
)]
fn the_proved_kernel_compares_a_shared_tail_once() {
    let nat = "\"Prim.Native.Nat.ℕ\"";
    let list = "f k (\"Prim.Native.Nat.◌+◌\" k (\\nat 1100)) t";
    let dir = Scratch::new("tails");
    for (each, tail, status) in [
        (format!("c r ({list})"), 50_000, 0),
        (format!("c r ({list})"), 50_001, 1),
        (format!("c r (cons (head ({list})) nil)"), 50_001, 0),
    ] {
        let text = format!(
            "data L : Type 0 where\n  nil : L\n  cons : {nat} → L → L\n\n\
             data LL : Type 0 where\n  e : LL\n  c : LL → L → LL\n\n\
             head : L → {nat}\nhead = λ l. elim L {{0}} (λ _. {nat}) (\\nat 0) (λ x _ _. x) l\n\n\
             p : {nat} → {nat} → L → L\np = λ x n t. elim {nat} {{0}} (λ _. L) t (λ _ r. cons x r) n\n\n\
             q : {nat} → {nat} → L → L\nq = λ x n t. elim {nat} {{0}} (λ _. L → L) (λ u. u) (λ _ r u. cons x (r u)) n t\n\n\
             all : ({nat} → {nat} → L → L) → L → LL\nall = λ f t. elim {nat} {{0}} (λ _. LL) e (λ k r. {each}) (\\nat 128)\n\n\
             t : (P : LL → Type 0) → P (all p (p (\\nat 0) (\\nat 50000) nil)) → P (all q (q (\\nat 0) (\\nat {tail}) nil))\n\
             t = λ P y. y\n"
        );
        let text = dir.put("t.core.antt", text);
        for [option, value] in [["--step-limit", "1500000"], ["--kernel", "new"]] {
            let args = [option, value, "--allow-native-ext", "nat", &text];
            ends(&args, status, &[]);
        }
    }
}

/// The proved kernel's loader cuts an application at 4,096 arguments, unless the declaration has a wider head.
#[test]
fn a_face_may_apply_a_wide_head() {
    let (to, zs) = ("N → ".repeat(4096), "z ".repeat(4096));
    let field =
        |last| format!("Type 0 where\n  c : (f : {to}N → D) (i : 𝕀) → D [i = 0 ↦ f {zs}{last}]");
    let path = |last| {
        format!("Type 0 where\n  p : {to}(i : 𝕀) → D\n  c : (i : 𝕀) → D [i = 0 ↦ p {zs}{last}]")
    };
    let sort = |last| {
        format!(
            "{to}N → Type 0 where\n  b : D {zs}z\n  c : (i : 𝕀) → D {zs}z [i = 0 ↦ hcom 0 1 (D {zs}{last}) [] b]"
        )
    };
    let dir = Scratch::new("wide");
    for (declared, status) in [
        (field("z"), 0),
        (field(""), 1),
        (field("z z"), 1),
        (path("i"), 0),
        (path("z"), 1),
        (sort("z"), 0),
        (sort("(s z)"), 1),
    ] {
        let text = format!("data N : Type 0 where\n  z : N\n  s : N → N\n\ndata D : {declared}\n");
        let text = dir.put("t.core.antt", text);
        for kernel in kernels() {
            ends(&["--kernel", kernel, &text], status, &[]);
        }
    }
}

/// `dear a` takes more steps than the limit allows. `w` calls `f` often with its seal open. Outside `w` it is shut.
#[test]
fn an_argument_of_a_sealed_function_is_not_computed() {
    let (nat, zero) = ("\"Prim.Native.Nat.ℕ\"", "(\\nat 0)");
    let times = |end: &str, step: &str, n: u64| {
        format!("(elim {nat} {{0}} (λ _. N) {end} (λ j r. {step}) (\\nat {n}))")
    };
    let read =
        |a: &str, then: &str| format!("elim {nat} {{0}} (λ _. N) {then} (λ _ _. {then}) {a}");
    let dir = Scratch::new("unread");
    for (callee, other, status) in [
        ("f", format!("(f (dear {zero}))"), 0),
        ("f", zero.into(), 1),
        ("h", format!("(h (dear {zero}))"), 0),
        ("h", zero.into(), 1),
    ] {
        let text = format!(
            "N : Type 0\nN = {nat}\n\ndear : N → N\ndear = λ a. {}\n\nsymbol p\n\n\
             sealed f : Sub (N → N) [Υ p ↦ λ a. {}]\n\nh : N → N\nh = λ a. {}\n\n\
             g : N → N\ng = λ a. {callee} (dear a)\n\n\
             q : (P : N → Type 0) → P (g {zero}) → P {other}\n\
             q = let w : [Υ p] → (P : N → Type 0) → P {} → P {zero} = λ [Υ p]. λ P y. y in λ P y. y\n",
            read("a", &times("a", "r", 1 << 40)),
            read("a", zero),
            read("(f a)", zero),
            times(zero, &read(&format!("({callee} j)"), "r"), 64),
        );
        let text = dir.put("t.core.antt", text);
        for kernel in kernels() {
            let args = ["--kernel", kernel, "--step-limit", "3000000"];
            ends(
                &[&args[..], &["--allow-native-ext", "nat", &text]].concat(),
                status,
                &[],
            );
        }
    }
}

/// What is derived from `D` is costly. The long labels are sent with whichever item comes first.
#[test]
fn a_costly_declaration_passes_in_either_order() {
    let labels = (0..100).map(|k| format!("f{}{k} : N", "x".repeat(1000)));
    let record = format!("{{{}}}", Vec::from_iter(labels).join("; "));
    let [wide, own, args] = ["N → ", "D → ", "a "].map(|it| it.repeat(1500));
    let data = format!(
        "data D : Type 0 where\n  r : {record} → D\n  w : {wide}D\n  c : (a : N) → {own}(i : 𝕀) → D [i = 0 ↦ w {args}]\n\n"
    );
    let idle = format!("t : Type 0\nt = {record}\n\n");
    let dir = Scratch::new("costly");
    for [a, b] in [[&data, &idle], [&idle, &data]] {
        let text = format!("data N : Type 0 where\n  z : N\n\n{a}{b}");
        let text = dir.put("t.core.antt", text);
        ends(&["--kernel", "new", &text], 0, &[]);
    }
}

#[test]
fn a_long_name_of_a_symbol_takes_little_memory() {
    let name = format!("{}.@{{{}}}", "a".repeat(40_000), ",".repeat(40_000));
    let dir = Scratch::new("symbol");
    let text = dir.put("t.core.antt", format!("symbol \"{name}\" ≤ ⊤\n"));
    ends(&["--process-memory", "256MiB", &text], 0, &[]);
}

#[test]
fn a_wrong_call_ends_with_2() {
    let dir = Scratch::new("usage");
    for args in [&[][..], &["--help"], &["-j", "0", "x"], &["--show"]] {
        ends(args, 2, &[]);
    }
    for flag in ["--memory-limit", "--process-memory", "--stack-size"] {
        ends(&[flag, "+1GiB", &dir.at("")], 2, &[flag, "MiB or GiB"]);
    }
    ends(&["--help"], 2, &["usage: antt-core"]);
    ends(&["--kernel", "x", "x"], 2, &["proved, new or both"]);
    ends(&["-j", "1", "-j", "2", "x"], 2, &["given twice"]);
    ends(&[&dir.at("nothing")], 2, &["nothing"]);
    ends(&[&dir.at("")], 1, &["hold no item"]);
    ends(&["-j", "\u{1b}"], 2, &["\\u{1b}"]);
    if cfg!(windows) {
        return; // (it has no such file names, and no `mkfifo`)
    }
    ends(&[&dir.put("\u{1b}", "")], 2, &["\\u{1b}\" is no folder"]);
    let pipe = dir.at("pipe.core.antt");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("it runs").success());
    ends(&[&pipe], 2, &["not a regular file"]);
}
