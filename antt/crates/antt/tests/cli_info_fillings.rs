// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! `antt info`'s fillings, and `antt tokens`, through the built binary (docs/tooling.md, "What antt filled in"): the two
//! ways to ask, the text and the JSON, `--step-limit`, and the exit statuses. What is printed for
//! which blank is unit-tested in `antt_elab` (`tests/fillings.rs`), and that what is printed is
//! right is held over the libraries by `fillings_oracle.rs`; this pins the command line's wiring.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A directory of this test's own under cargo's target tmp dir, created.
fn fresh(tag: &str) -> PathBuf {
    let dir = option_env!("CARGO_TARGET_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!(
            "antt-test-info-fillings-{tag}-{}",
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a directory of the test's own");
    common::scratch_project(&dir);
    dir
}

fn antt(dir: &Path, args: &[&str]) -> Output {
    Command::new(common::antt_program())
        .env("ANTT_CACHE_DIR", dir.join("cache"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("antt runs")
}

fn said(o: &Output) -> String {
    common::said(&o.stdout)
}

/// The one JSON object that `o` printed, each of its `file`s written with `/`.
fn json_of(o: &Output) -> serde_json::Value {
    let mut json = serde_json::from_str(&said(o)).expect("one JSON object");
    common::slashed_files(&mut json);
    json
}

const TEXT: &str = "\
pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub idf : {A : Type 0} → A → A
idf x = x

abbrev t : ℕ
t = idf {A = _} (idf zero)
";

/// `TEXT` with every blank written.
const WRITTEN: &str = "\
pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

abbrev pub idf : {A : Type 0} → A → A
idf x = x

abbrev t : ℕ
t = idf {A = ℕ} (idf {A = ℕ} zero)
";

fn changed(text: &str, fillings: &serde_json::Value) -> String {
    let (mut out, mut from) = (Vec::new(), 0);
    for c in fillings["edits"].as_array().expect("edits") {
        let n = |k: &str| c[k].as_u64().expect("a number") as usize;
        out.extend_from_slice(&text.as_bytes()[from..n("offset")]);
        out.extend_from_slice(c["insert"].as_str().expect("a text").as_bytes());
        from = n("offset") + n("delete");
    }
    out.extend_from_slice(&text.as_bytes()[from..]);
    String::from_utf8(out).expect("changes fall between characters")
}

#[test]
fn asked_of_a_file_it_gives_every_blank_and_the_changes_that_write_them() {
    let dir = fresh("file");
    common::write(dir.join("T.antt"), TEXT).expect("written");
    let out = antt(&dir, &["info", "--json", "T.antt"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let j: serde_json::Value = json_of(&out);
    assert_eq!(j["file"], "T.antt");
    let f = &j["fillings"];
    assert_eq!(f["stopped"], serde_json::Value::Null);
    let blanks = f["blanks"].as_array().expect("blanks");
    let kinds: Vec<&str> = blanks.iter().filter_map(|b| b["kind"].as_str()).collect();
    assert_eq!(kinds, ["underscore", "implicit"], "{f}");
    assert!(blanks.iter().all(|b| b["text"] == "ℕ"), "{f}");
    assert_eq!(
        (&blanks[1]["head"], &blanks[1]["argument"]),
        (&"idf".into(), &"A".into())
    );
    assert_eq!(
        blanks[0]["ask_at"],
        serde_json::json!({"line": 9, "column": 14})
    );
    assert_eq!(changed(TEXT, f), WRITTEN);
    // the text: one line for each blank, and the edits
    let text = said(&antt(&dir, &["info", "T.antt"]));
    assert!(
        text.contains("T.antt:9:14: `_` is `ℕ`\n")
            && text.contains("T.antt:9:18: {A} of `idf` is `ℕ`\n")
            && text.contains("make ALL these edits")
            && text.contains("  T.antt:9:14: replace `_` by `ℕ`\n")
            && text.contains("  T.antt:9:21: insert ` {A = ℕ}`\n"),
        "{text}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// What `U` imports beside `TEXT`.
const COLORS: &str = "\
pub data Col : Type 0 where
  red : Col

pub data Is : Col → Type 0 where
  is : (c : Col) → Is c

abbrev pub Red : Type 0
Red = Is red

abbrev pub r : Red
r = is red

abbrev pub same : {c : Col} → Is c → Is c
same x = x

infixl 20 -◌

pub -◌ : Col → Col
-◌ c = c

abbrev pub Neg : Type 0
Neg = Is (- red)

abbrev pub n : Neg
n = is (- red)
";

/// `antt info --json U.antt`'s fillings, where `U` holds `text` and stands beside `T` (`TEXT`) and `Cols` (`COLORS`).
fn fillings_beside(dir: &Path, text: &str) -> serde_json::Value {
    common::write(dir.join("T.antt"), TEXT).expect("written");
    common::write(dir.join("Cols.antt"), COLORS).expect("written");
    common::write(dir.join("U.antt"), text).expect("written");
    let out = antt(dir, &["info", "--json", "U.antt"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let j: serde_json::Value = json_of(&out);
    j["fillings"].clone()
}

/// A solution can name what the file does not bring in: here `red`, where `U` brings other names of `Cols`. The texts then
/// write its whole path.
/// (Both texts are refused at `red` in one elaboration. That moves the name on by one way of writing it, not by two.)
#[test]
fn a_name_that_the_file_does_not_bring_in_is_written_whole() {
    let dir = fresh("whole");
    let u = "\
from scratch.Cols use Red, r, same
from scratch.T use ℕ, zero, idf

abbrev pub a : ℕ
a = idf zero

abbrev pub b : Red
b = same r

abbrev pub b' : Red
b' = same r
";
    let f = fillings_beside(&dir, u);
    let blanks = f["blanks"].as_array().expect("blanks");
    let texts: Vec<&str> = blanks.iter().filter_map(|b| b["text"].as_str()).collect();
    assert_eq!(texts, ["ℕ", "scratch.Cols.red", "scratch.Cols.red"], "{f}");
    let written = "\
from scratch.Cols use Red, r, same
from scratch.T use ℕ, zero, idf

abbrev pub a : ℕ
a = idf {A = ℕ} zero

abbrev pub b : Red
b = same {c = scratch.Cols.red} r

abbrev pub b' : Red
b' = same {c = scratch.Cols.red} r
";
    assert_eq!(changed(u, &f), written);
    common::write(dir.join("U.antt"), written).expect("written");
    let out = antt(&dir, &["check", "U.antt"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A name of a module that the file reaches only through another is written whole: `U` imports `W`, which imports `Cols`.
#[test]
fn a_name_of_a_module_that_the_file_does_not_import_is_written_whole() {
    let dir = fresh("whole-new-module");
    let w = "\
from scratch.Cols use Col, Is, Red, r

abbrev pub Red' : Type 0
Red' = Red

abbrev pub w : Red'
w = r

abbrev pub same' : {c : Col} → Is c → Is c
same' x = x
";
    common::write(dir.join("W.antt"), w).expect("written");
    let u = "from scratch.W use Red', w, same'\n\nabbrev pub b : Red'\nb = same' w\n";
    let f = fillings_beside(&dir, u);
    let written = "from scratch.W use Red', w, same'\n\nabbrev pub b : Red'\nb = same' {c = scratch.Cols.red} w\n";
    assert_eq!(changed(u, &f), written, "{f}");
    common::write(dir.join("U.antt"), written).expect("written");
    let out = antt(&dir, &["check", "U.antt"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// An instance is written whole: a `use` line would offer it to the look-up in `q`, which has a hole and so is compared by its status alone.
#[test]
fn an_instance_is_written_whole() {
    let dir = fresh("whole-instance");
    let w = "\
from scratch.T use ℕ, zero

pub record C : Type 0 where
  pub v : ℕ

pub data Of (c : C) : Type 0 where
  of : Of c

instance pub far : C
far = record { v = zero }

pub a : Of far
a = of

pub un : {c : C} → Of c → ℕ
un x = zero

pub found : ⦃c : C⦄ → Type 0
found = ℕ
";
    common::write(dir.join("W.antt"), w).expect("written");
    let u = |c: &str| {
        format!(
            "from scratch.T use ℕ, zero\nfrom scratch.W use C, a, un, found\n\ninstance near : C\nnear = record {{ v = zero }}\n\nt : ℕ\nt = un{c} a\n\nq : found\nq = ?\n"
        )
    };
    let f = fillings_beside(&dir, &u(""));
    assert_eq!(changed(&u(""), &f), u(" {c = scratch.W.far}"), "{f}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Where the file's own scope covers the library's name, the path stands behind `package.`, or it would be read in that scope: under a declaration, under a
/// name that a line brings, and under a child. The changed text checks.
#[test]
fn under_a_cover_the_path_begins_at_the_libraries() {
    let dir = fresh("whole-under-a-cover");
    for (what, header, below) in [
        (
            "a declaration",
            "",
            "\nabbrev scratch : Type 1\nscratch = Type 0\n",
        ),
        (
            "a name that a line brings",
            "use package.scratch.T as scratch\n",
            "",
        ),
        ("a child", "mod scratch\n", ""),
    ] {
        // (last, since whoever writes a file here gives each file a `mod` line)
        if what == "a child" {
            std::fs::create_dir_all(dir.join("U")).expect("a folder");
            common::write(dir.join("U/scratch.antt"), "").expect("written");
        }
        let text = |c: &str| {
            format!(
                "{header}from package.scratch.Cols use Red, r, same\n\nabbrev pub b : Red\nb = same{c} r\n{below}"
            )
        };
        let u = text("");
        let f = fillings_beside(&dir, &u);
        let written = text(" {c = package.scratch.Cols.red}");
        assert_eq!(changed(&u, &f), written, "{what}: {f}");
        common::write(dir.join("U.antt"), written).expect("written");
        let out = antt(&dir, &["check", "U.antt"]);
        assert_eq!(out.status.code(), Some(0), "{what}: {out:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A file whose header has a glob gets its fillings, alone and in a group, and through a row that denotes a module. A name that the glob brings is written bare, and the
/// changed text checks. (The editor's table has two rows that begin where the glob's path begins: the module's part of the path, and the whole token.)
#[test]
fn a_file_with_a_glob_gets_its_fillings() {
    let dir = fresh("glob");
    std::fs::create_dir_all(dir.join("U")).expect("a folder");
    common::write(dir.join("U/Kid.antt"), COLORS).expect("written");
    common::write(dir.join("U/Way.antt"), "pub use scratch.U.Kid as K\n").expect("written");
    for glob in [
        "from scratch.U.Kid use *",
        "from scratch.U use Kid.*",
        "from scratch.U.Way.K use *",
    ] {
        let u = format!("pub mod Kid\nmod Way\n{glob}\n\nabbrev pub b : Red\nb = same r\n");
        let f = fillings_beside(&dir, &u);
        let written =
            format!("pub mod Kid\nmod Way\n{glob}\n\nabbrev pub b : Red\nb = same {{c = red}} r\n");
        assert_eq!(changed(&u, &f), written, "{glob}: {f}");
        common::write(dir.join("U.antt"), written).expect("written");
        let out = antt(&dir, &["check", "U.antt"]);
        assert_eq!(out.status.code(), Some(0), "{glob}: {out:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A name that the module under a qualifier passes on is written behind that qualifier, and no line is added: `U` has `use scratch.W`, and `W` says
/// `pub from scratch.Cols use red`.
#[test]
fn a_name_that_a_qualifiers_module_passes_on_is_written_behind_the_qualifier() {
    let dir = fresh("behind-a-passer");
    let w = "\
from scratch.Cols use Col, Is, Red, r
pub from scratch.Cols use red

abbrev pub Red' : Type 0
Red' = Red

abbrev pub w : Red'
w = r

abbrev pub same' : {c : Col} → Is c → Is c
same' x = x
";
    common::write(dir.join("W.antt"), w).expect("written");
    let u =
        "use scratch.W\nfrom scratch.W use Red', w, same'\n\nabbrev pub b : Red'\nb = same' w\n";
    let f = fillings_beside(&dir, u);
    let written = "use scratch.W\nfrom scratch.W use Red', w, same'\n\nabbrev pub b : Red'\nb = same' {c = W.red} w\n";
    assert_eq!(changed(u, &f), written, "{f}");
    common::write(dir.join("U.antt"), written).expect("written");
    let out = antt(&dir, &["check", "U.antt"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// The header gives no spelling for a constructor whose spelling another constructor of its module shares: it is written behind its data type. So is a
/// constructor whose type alone the header brings, and no `use` line is added. The declared name is tried first: a
/// constructor that the header brings, and whose name a later module of the session declares too, stays bare. And a field's function,
/// whose declared name holds a dot, is written behind its module's qualifier.
#[test]
fn a_constructor_is_written_behind_its_data_type_where_it_has_no_way_of_its_own() {
    let dir = fresh("behind-its-type");
    let twin = "\
pub data Col : Type 0 where
  red : Col

pub data Hue : Type 0 where
  red : Hue

pub data Is : Col → Type 0 where
  is : (c : Col) → Is c

abbrev pub r : Is Col.red
r = is Col.red

abbrev pub same : {c : Col} → Is c → Is c
same x = x
";
    common::write(dir.join("Twin.antt"), twin).expect("written");
    let later = "from scratch.Cols use Col\n\npub data Hue : Type 0 where\n  red : Hue\n";
    common::write(dir.join("Later.antt"), later).expect("written");
    let rec = "\
pub data Col : Type 0 where
  red : Col

pub record R : Type 0 where
  pub f : Col

pub data By : (R → Col) → Type 0 where
  by : (g : R → Col) → By g

abbrev pub m : By R.f
m = by R.f

abbrev pub same : {g : R → Col} → By g → By g
same x = x
";
    common::write(dir.join("Rec.antt"), rec).expect("written");
    let nat = "pub data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nabbrev pub r : {a : ℕ} → Path ℕ a a\nr {a = a} = λ i. a\n";
    common::write(dir.join("N.antt"), nat).expect("written");
    for (u, written) in [
        (
            "use scratch.Twin as Q\n\nabbrev pub b : Q.Is Q.Col.red\nb = Q.same Q.r\n",
            "use scratch.Twin as Q\n\nabbrev pub b : Q.Is Q.Col.red\nb = Q.same {c = Q.Col.red} Q.r\n",
        ),
        (
            "from scratch.Twin use Col, Is, r, same\n\nabbrev pub b : Is Col.red\nb = same r\n",
            "from scratch.Twin use Col, Is, r, same\n\nabbrev pub b : Is Col.red\nb = same {c = Col.red} r\n",
        ),
        // (a spelling that nothing shares: `Cols` has one `red`, which a variable of the file's is spelled like, so that no line can bring it)
        (
            "from scratch.Cols use Col, Red, r, same\n\nabbrev pub keep : Col → Col\nkeep red = red\n\nabbrev pub b : Red\nb = same r\n",
            "from scratch.Cols use Col, Red, r, same\n\nabbrev pub keep : Col → Col\nkeep red = red\n\nabbrev pub b : Red\nb = same {c = Col.red} r\n",
        ),
        // (brought bare, and declared again by a module that comes later in the session)
        (
            "from scratch.Cols use Col, Red, red, r, same\nfrom scratch.Later use Hue\n\nabbrev pub b : Red\nb = same r\n",
            "from scratch.Cols use Col, Red, red, r, same\nfrom scratch.Later use Hue\n\nabbrev pub b : Red\nb = same {c = red} r\n",
        ),
        // (two texts are refused at one name, and the first refusal has the second text written anew)
        (
            "from scratch.N use ℕ, r\n\nx : Path ℕ 2 2\nx = r\n\ny : Path ℕ 1 1\ny = r\n",
            "from scratch.N use ℕ, r\n\nx : Path ℕ 2 2\nx = r {a = ℕ.suc (ℕ.suc ℕ.zero)}\n\ny : Path ℕ 1 1\ny = r {a = ℕ.suc ℕ.zero}\n",
        ),
        // (a field's function)
        (
            "use scratch.Rec as Q\n\nabbrev pub b : Q.By Q.R.f\nb = Q.same Q.m\n",
            "use scratch.Rec as Q\n\nabbrev pub b : Q.By Q.R.f\nb = Q.same {g = Q.R.f} Q.m\n",
        ),
    ] {
        let f = fillings_beside(&dir, u);
        assert_eq!(changed(u, &f), written, "{f}");
        common::write(dir.join("U.antt"), written).expect("written");
        let out = antt(&dir, &["check", "U.antt"]);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// An operator's name is written whole.
#[test]
fn an_operator_is_written_whole() {
    let dir = fresh("whole-dash");
    let u = "from scratch.Cols use Neg, n, same\n\nabbrev pub b : Neg\nb = same n\n";
    let f = fillings_beside(&dir, u);
    let written = changed(u, &f);
    assert!(written.contains("scratch.Cols.-◌ "), "{f}");
    common::write(dir.join("U.antt"), &written).expect("written");
    let out = antt(&dir, &["check", "U.antt"]);
    assert_eq!(out.status.code(), Some(0), "{written}\n{out:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Where the file has a `red` of its own, a declaration or a variable, the constructor is written whole, and the header stays.
#[test]
fn a_name_that_the_file_has_for_something_else_is_written_whole() {
    let dir = fresh("whole-taken");
    for own in ["red : ℕ\nred = zero\n", "keep : ℕ → ℕ\nkeep red = red\n"] {
        let u = |c: &str| {
            format!(
                "from scratch.T use ℕ, zero\nfrom scratch.Cols use Red, r, same\n\nabbrev pub b : Red\nb = same{c} r\n\n{own}"
            )
        };
        let f = fillings_beside(&dir, &u(""));
        assert_eq!(changed(&u(""), &f), u(" {c = scratch.Cols.red}"), "{f}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A blank goes by the signature of the function that the text calls, whatever another module declares under that name.
#[test]
fn a_blank_goes_by_the_function_that_is_called() {
    let dir = fresh("namesake");
    let w = "from scratch.T use ℕ\n\npub idf : ℕ → ℕ\nidf n = n\n\npub it : ℕ\nit = ℕ.zero\n";
    common::write(dir.join("W.antt"), w).expect("written");
    for lines in [["T use ℕ, idf", "W use it"], ["W use it", "T use ℕ, idf"]] {
        let u = |a: &str| {
            let [one, other] = lines;
            format!("from scratch.{one}\nfrom scratch.{other}\n\nb : ℕ\nb = idf{a} it\n")
        };
        let f = fillings_beside(&dir, &u(""));
        assert_eq!(changed(&u(""), &f), u(" {A = ℕ}"), "{f}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// What a `use` line gives a name is not written again, in a blank's text or before its place.
#[test]
fn a_name_that_passes_terms_is_written_without_them() {
    let dir = fresh("applied");
    let w = "mod W {A : Type 0} (a : A) where\n\npub data D : Type 0 where\n  d : D\n\npub k : {B : Type 0} → B → A\nk b = a\n";
    common::write(dir.join("W.antt"), w).expect("written");
    let u = |[a, b, c, e]: [&str; 4]| {
        format!(
            "from scratch.T use ℕ, zero, suc, idf\nfrom scratch.W{a} zero use D, k\nuse scratch.W{a} (suc zero) as S\n\n\
             f : D → S.D → ℕ\nf x y = k{b} (idf{b} x)\n\ng : S.D → ℕ\ng y = S.k{c} y\n\n\
             h : (n : ℕ) → scratch.W.D{a} n → ℕ\nh n y = k{e} y\n"
        )
    };
    let f = fillings_beside(&dir, &u([""; 4]));
    let [of_b, of_c, of_e] = ["D", "S.D", "scratch.W.D n"].map(|it| format!(" {{B = {it}}}"));
    let written = u([" {A = ℕ}", &of_b, &of_c, &of_e]).replace("idf {B", "idf {A");
    assert_eq!(changed(&u([""; 4]), &f), written, "{f}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Holds `answer`, one of `antt tokens` or of `antt info --json`, to the readers that stand beside its writers in `antt_lsp::info`: each word of a
/// closed set is read as a value, and the keys of each site, and of each entry of `files`, as what it lies in. Adds to `read` how many were read: kinds,
/// bounds, severities, sites in a file, and sites in a compiled-in text. (No host is here to build a module.)
fn reads_back(answer: &serde_json::Value, read: &mut [usize; 5]) {
    use antt_lsp::info::{Home, cut_named, kind_named, severity_named};
    let list = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
    let mut home = |site: &serde_json::Value, file: &serde_json::Value| {
        let (within, file) = (site["in"].as_str(), file.as_str());
        let (within, file) = (within.expect("a word"), file.expect("a string"));
        match Home::read(within, file, site["name"].as_str()) {
            Some(Home::File(_)) => read[3] += 1,
            Some(Home::Prelude(_)) => read[4] += 1,
            Some(Home::Built(_)) | None => panic!("{site} beside {file}"),
        }
    };
    let rows = match answer.get("tokens") {
        Some(rows) => list(rows),
        None => vec![answer.clone()],
    };
    let (mut kinds, mut cuts) = (0, 0);
    for row in &rows {
        if let Some(kind) = row["token"]["kind"].as_str() {
            assert!(kind_named(kind).is_some(), "{row}");
            kinds += 1;
        }
        for site in list(&row["definitions"]).iter().chain(row.get("made_from")) {
            home(site, &site["file"]);
        }
        for brought in list(&row["brings"]).iter().chain(&list(&row["joins"])) {
            let kind = brought["kind"].as_str().expect("a word");
            assert!(kind_named(kind).is_some(), "{row}");
            kinds += 1;
            assert!(brought["unfoldable"].is_boolean(), "{row}");
            for site in list(&brought["definitions"]) {
                home(&site, &site["file"]);
            }
        }
        for text in ["declared", "instantiated"] {
            if let Some(by) = row["hover"]["cut"][text].as_str() {
                assert!(cut_named(by).is_some(), "{row}");
                cuts += 1;
            }
        }
    }
    let (files, files_in) = (list(&answer["files"]), list(&answer["files_in"]));
    assert_eq!(files.len(), files_in.len(), "{answer}");
    for (file, within) in files.iter().zip(&files_in) {
        home(within, file);
    }
    read[0] += kinds;
    read[1] += cuts;
    for d in list(&answer["diagnostics"]) {
        let severity = d["severity"].as_str().expect("a word");
        assert!(severity_named(severity).is_some(), "{d}");
        read[2] += 1;
    }
}

/// The row of a glob, `from a.b use *`, has one more key, `brings`, in `antt tokens` and in `antt info --json` alike: what the glob brings into the file, which the text
/// does not show. The answer is the same with no cache, into an empty cache and over a full one. A glob that brings nothing has the empty list, one that is
/// refused has no such key, and no other row has it. The text form has a line for each name.
#[test]
fn a_globs_row_says_what_the_glob_brings() {
    let dir = fresh("globs");
    std::fs::create_dir_all(dir.join("src/F")).expect("a directory");
    // (the headers are written by hand)
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).expect("written");
    let project = r#"{ "name": "p" }"#;
    write("antt-project.json", project);
    write("src/Lib.antt", "pub mod F\npub mod Other\n");
    write("src/Other.antt", "pub o : Type 1\no = Type 0\n");
    let f = "mod K\nmod Idle\npub from p.F.K use *\nfrom p.F.Idle use *\n";
    write("src/F.antt", f);
    // (it passes on a name of a third file)
    let k = "pub from p.Other use o\n\npub data C : Type 0 where\n  c : C\n\npub k : C\nk = c\n\nhidden : C\nhidden = c\n";
    write("src/F/K.antt", k);
    write("src/F/Idle.antt", "hidden : Type 1\nhidden = Type 0\n");
    let mut read = [0; 5];
    let mut json = |args: &[&str]| -> serde_json::Value {
        let out = antt(&dir, args);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let answer = json_of(&out);
        reads_back(&answer, &mut read);
        answer
    };
    let whole = json(&["tokens", "--no-cache", "src/F.antt"]);
    assert_eq!(whole["diagnostics"], serde_json::json!([]), "{whole}");
    assert_eq!(whole["version"], 3);
    for filled in ["into an empty cache", "over a full one"] {
        assert_eq!(json(&["tokens", "src/F.antt"]), whole, "{filled}");
    }
    let rows = whole["tokens"].as_array().expect("tokens");
    let globs: Vec<&serde_json::Value> = (rows.iter())
        .filter(|row| row.get("brings").is_some())
        .collect();
    let [of_k, of_idle] = globs[..] else {
        panic!("two rows: {globs:?}")
    };
    assert_eq!(
        (&of_k["token"]["text"], &of_k["token"]["kind"]),
        (&"p.F.K".into(), &"module".into())
    );
    // (the token itself leads to the module's file)
    let file = &of_k["definitions"][0]["file"];
    assert!(
        file.as_str().is_some_and(|f| f.ends_with("/src/F/K.antt")),
        "{of_k}"
    );
    let file = file.as_str().expect("a path");
    let other = file.replace("/src/F/K.antt", "/src/Other.antt");
    let site = |file: &str, line: u32, column: u32, end: u32| serde_json::json!([{"file": file, "in": "file", "line": line, "column": column, "end_column": end}]);
    assert_eq!(
        of_k["brings"],
        serde_json::json!([
            {"name": "C", "kind": "data-type", "definitions": site(file, 3, 10, 11), "unfoldable": false},
            {"name": "c", "kind": "constructor", "definitions": site(file, 4, 3, 4), "unfoldable": false},
            {"name": "k", "kind": "definition", "definitions": site(file, 6, 5, 6), "unfoldable": false},
            {"name": "o", "kind": "definition", "definitions": site(&other, 1, 5, 6), "unfoldable": false},
        ])
    );
    assert_eq!(of_idle["token"]["text"], "p.F.Idle");
    assert_eq!(of_idle["brings"], serde_json::json!([]));
    // (neither joins a leaf)
    for row in [of_k, of_idle] {
        assert_eq!(row["joins"], serde_json::json!([]), "{row}");
    }
    // asked at the one position
    for (position, row) in [("src/F.antt:3:10", of_k), ("src/F.antt:4:6", of_idle)] {
        let asked = json(&["info", "--json", position]);
        assert_eq!(asked["brings"], row["brings"], "{position}");
    }
    assert_eq!(
        json(&["info", "--json", "src/F.antt:1:5"]).get("brings"),
        None
    );
    let text = said(&antt(&dir, &["info", "src/F.antt:3:10"]));
    let shown = format!(
        "src/F.antt:3:10: module `p.F.K`\n  defined at:  {file}:1:1\n  brings:      data-type `C`, defined at {file}:3:10\n  \
         brings:      constructor `c`, defined at {file}:4:3\n  brings:      definition `k`, defined at {file}:6:5\n  \
         brings:      definition `o`, defined at {other}:1:5\n"
    );
    assert!(text.starts_with(&shown), "{text}");
    let text = said(&antt(&dir, &["info", "src/F.antt:4:6"]));
    assert!(text.contains("\n  brings:      nothing\n"), "{text}");
    // a glob that is refused lacks the key, and the globs that were read before it keep it
    write("src/F.antt", &format!("{f}from p.Other use *\n"));
    let refused = json(&["tokens", "src/F.antt"]);
    assert_eq!(refused["diagnostics"][0]["severity"], "error", "{refused}");
    let with_the_key: Vec<&serde_json::Value> =
        (refused["tokens"].as_array().expect("tokens").iter())
            .filter(|row| row.get("brings").is_some())
            .map(|row| &row["token"]["text"])
            .collect();
    assert_eq!(with_the_key, ["p.F.K", "p.F.Idle"]);
    std::fs::remove_dir_all(&dir).ok();
}

/// On a glob's row each entry of `brings` says whether the glob passes on the right to unfold the name, which the line's own `unfoldable` does not tell. A second key,
/// `joins`, lists the names of the file's leaves whose rows the glob's marks join, which are not among what it brings. Both are the same in `antt tokens` and in
/// `antt info --json`, with no cache, into an empty cache and over a full one. The text form says which names are passed on unfoldable, and has a line for each name that is joined.
#[test]
fn a_globs_row_says_what_comes_unfoldable_and_what_the_glob_joins() {
    let dir = fresh("glob-marks");
    std::fs::create_dir_all(dir.join("src/Top")).expect("a directory");
    // (the headers are written by hand)
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).expect("written");
    let project = r#"{ "name": "p" }"#;
    write("antt-project.json", project);
    write("src/Lib.antt", "pub mod Top\npub mod Src\n");
    write("src/Src.antt", "unfoldable pub u : Type 1\nu = Type 0\n");
    write("src/Top/Sh.antt", "pub from p.Src use u\n");
    let inner = "pub kept : Type 1\nkept = Type 0\n\nunfoldable pub routed : Type 1\nrouted = Type 0\n\nunfoldable pub free : Type 1\nfree = Type 0\n";
    write("src/Top/Inner.antt", inner);
    let top = "mod Sh\nmod Inner\nunfoldable pub from p.Top.Sh use *\nfrom p.Top.Inner use kept\npub from p.Top.Inner use routed\nunfoldable pub from p.Top.Inner use *\n";
    write("src/Top.antt", top);
    let mut read = [0; 5];
    let mut json = |args: &[&str]| -> serde_json::Value {
        let out = antt(&dir, args);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let answer = json_of(&out);
        reads_back(&answer, &mut read);
        answer
    };
    let whole = json(&["tokens", "--no-cache", "src/Top.antt"]);
    assert_eq!(whole["diagnostics"], serde_json::json!([]), "{whole}");
    assert_eq!(whole["version"], 3);
    for filled in ["into an empty cache", "over a full one"] {
        assert_eq!(json(&["tokens", "src/Top.antt"]), whole, "{filled}");
    }
    let rows = whole["tokens"].as_array().expect("tokens");
    let globs: Vec<&serde_json::Value> = (rows.iter())
        .filter(|row| row.get("joins").is_some())
        .collect();
    let [of_sh, of_inner] = globs[..] else {
        panic!("two rows: {globs:?}")
    };
    let file = |name: &str| {
        let top = of_sh["definitions"][0]["file"].as_str().expect("a path");
        top.replace("/src/Top/Sh.antt", name)
    };
    let (src, inner) = (file("/src/Src.antt"), file("/src/Top/Inner.antt"));
    let entry = |name: &str, file: &str, line: u32, column: u32, unfoldable: bool| {
        let end = column + name.len() as u32;
        serde_json::json!({"name": name, "kind": "definition", "unfoldable": unfoldable, "definitions": [
            {"file": file, "in": "file", "line": line, "column": column, "end_column": end},
        ]})
    };
    // `p.Top.Sh` passes `u` on by a plain `pub use`, so the marked glob has no right to pass on
    assert_eq!(of_sh["token"]["text"], "p.Top.Sh");
    assert_eq!(
        of_sh["brings"],
        serde_json::json!([entry("u", &src, 1, 16, false)])
    );
    assert_eq!(of_sh["joins"], serde_json::json!([]));
    // the glob makes `kept`'s row `pub`, and gives `routed`'s the right to unfold
    assert_eq!(of_inner["token"]["text"], "p.Top.Inner");
    assert_eq!(
        of_inner["brings"],
        serde_json::json!([entry("free", &inner, 7, 16, true)])
    );
    assert_eq!(
        of_inner["joins"],
        serde_json::json!([
            entry("kept", &inner, 1, 5, false),
            entry("routed", &inner, 4, 16, true)
        ])
    );
    // asked at the one position
    for (position, row) in [
        ("src/Top.antt:3:21", of_sh),
        ("src/Top.antt:6:21", of_inner),
    ] {
        let asked = json(&["info", "--json", position]);
        for key in ["brings", "joins"] {
            assert_eq!(asked[key], row[key], "{position}");
        }
    }
    let leaf = json(&["info", "--json", "src/Top.antt:4:22"]);
    assert_eq!(
        (leaf["token"]["text"].as_str(), leaf.get("joins")),
        (Some("kept"), None)
    );
    let text = said(&antt(&dir, &["info", "src/Top.antt:6:21"]));
    let shown = format!(
        "src/Top.antt:6:21: module `p.Top.Inner`\n  defined at:  {inner}:1:1\n  brings:      definition `free`, defined at {inner}:7:16, passed on unfoldable\n  \
         joins leaf:  definition `kept`, defined at {inner}:1:5\n  joins leaf:  definition `routed`, defined at {inner}:4:16, passed on unfoldable\n"
    );
    assert!(text.starts_with(&shown), "{text}");
    let text = said(&antt(&dir, &["info", "src/Top.antt:3:21"]));
    assert!(
        text.contains(&format!(
            "\n  brings:      definition `u`, defined at {src}:1:16\n"
        )),
        "{text}"
    );
    assert!(!text.contains("joins leaf:"), "{text}");
    // what the answer says is what another module finds: `kept` can be named through `p.Top`; of the four only `routed` and `free` can be unfolded through it
    write("src/Lib.antt", "pub mod Top\npub mod Src\npub mod User\n");
    for (line, accepted) in [
        ("from p.Top use u, kept, routed, free", true),
        ("unfoldable from p.Top use routed, free", true),
        ("unfoldable from p.Top use u", false),
        ("unfoldable from p.Top use kept", false),
    ] {
        write("src/User.antt", &format!("{line}\n"));
        let errors = json(&["tokens", "src/User.antt"])["diagnostics"]
            .as_array()
            .is_some_and(|all| all.iter().any(|d| d["severity"] == "error"));
        assert_eq!(!errors, accepted, "{line}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// `antt tokens FILE` lists what `antt info --json FILE:LINE:COL` says at each token that the editor
/// colors, less the fillings, and gives once what belongs to the file. `U` imports `T`, so some names
/// are defined in another file. Every answer that the test meets is held to the readers in Rust ([`reads_back`]).
#[test]
fn tokens_lists_at_every_token_what_info_answers_there() {
    let dir = fresh("tokens");
    std::fs::create_dir_all(dir.join("src")).expect("a directory");
    let project = r#"{ "name": "p" }"#;
    common::write(dir.join("antt-project.json"), project).expect("written");
    common::write(dir.join("src/T.antt"), TEXT).expect("written");
    let u = "from p.T use ℕ, zero, idf\n\nabbrev pub u : ℕ\nu = idf zero\n";
    common::write(dir.join("src/U.antt"), u).expect("written");
    let read = std::cell::RefCell::new([0; 5]);
    let json = |args: &[&str]| -> serde_json::Value {
        let out = antt(&dir, args);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let answer = json_of(&out);
        reads_back(&answer, &mut read.borrow_mut());
        answer
    };
    let listed = |file: &str, texts: &str| -> Vec<serde_json::Value> {
        let whole = json(&["tokens", file]);
        assert_eq!(whole.as_object().expect("an object").len(), 8, "{whole}");
        assert_eq!(whole["caught"], serde_json::json!([]));
        assert_eq!(whole["version"], 3);
        let tokens = whole["tokens"].as_array().expect("tokens");
        let said: Vec<&str> = tokens
            .iter()
            .filter_map(|t| t["token"]["text"].as_str())
            .collect();
        assert_eq!(said.join(" "), texts);
        // each answer numbers files by its own `files`, so the numbers are made paths before the two are compared
        let with_paths = |mut token: serde_json::Value, files: &serde_json::Value| {
            for text in ["declared", "instantiated"] {
                let names = token["hover"]["names"][text].as_array_mut();
                for name in names.into_iter().flatten() {
                    let path = files.get(name[2].as_u64().expect("a place") as usize);
                    name[2] = path.expect("a place in the list").clone();
                }
            }
            token
        };
        for t in tokens {
            let spec = format!("{file}:{}:{}", t["line"], t["column"]);
            let mut asked = json(&["info", "--json", &spec]);
            let files = asked["files"].take();
            let mut asked = with_paths(asked, &files);
            let t = &with_paths(t.clone(), &whole["files"]);
            let asked = asked.as_object_mut().expect("an object");
            asked.remove("fillings");
            asked.remove("files");
            asked.remove("files_in");
            for of_the_file in ["version", "file", "diagnostics", "refused", "caught"] {
                assert_eq!(
                    asked.remove(of_the_file).as_ref(),
                    Some(&whole[of_the_file])
                );
            }
            assert_eq!(t.as_object(), Some(&*asked));
        }
        tokens.clone()
    };
    // what the editor colors, in order: no punctuation, no `_`, and not the `A` of `{A = _}`
    let t = listed(
        "src/T.antt",
        "pub data ℕ Type 0 where zero ℕ suc ℕ ℕ abbrev pub idf A Type 0 A A idf x x abbrev t ℕ t idf idf zero",
    );
    // the second `idf` of the last line: its kind, where it is defined, its type
    let used = &t[t.len() - 2];
    assert_eq!((&used["line"], &used["column"]), (&9.into(), &18.into()));
    assert_eq!(used["token"]["kind"], "definition");
    assert_eq!(
        used["definitions"],
        serde_json::json!([{"file": "src/T.antt", "in": "file", "line": 5, "column": 12, "end_column": 15}])
    );
    assert_eq!(used["hover"]["declared"], "idf : {A : Type 0} → A → A");
    // a name of another file: that file's path, and the place in it
    let u = listed(
        "src/U.antt",
        "from p.T use ℕ zero idf abbrev pub u ℕ u idf zero",
    );
    let there = &u[u.len() - 2]["definitions"][0];
    let file = there["file"].as_str().expect("a path");
    assert!(file.ends_with("/src/T.antt"), "{there}");
    assert_eq!((&there["line"], &there["column"]), (&5.into(), &12.into()));
    // a module's name: the start of its file, an empty place
    let module = &u[1]["definitions"][0];
    assert_eq!(
        [&module["line"], &module["column"], &module["end_column"]],
        [1, 1, 1]
    );
    // so has the name on the `mod` line that declares a module, though the root imports nothing
    let root = "pub mod T\npub mod U\n";
    std::fs::write(dir.join("src/Lib.antt"), root).expect("written");
    let lib = listed("src/Lib.antt", "pub mod T pub mod U");
    assert_eq!(
        (&lib[2]["token"]["kind"], &lib[2]["hover"]),
        (&"module".into(), &serde_json::Value::Null)
    );
    let [child] = &lib[2]["definitions"].as_array().expect("sites")[..] else {
        panic!("one site: {}", lib[2])
    };
    assert_eq!(child, module);
    assert_eq!(child["in"], "file");
    let text = said(&antt(&dir, &["info", "src/Lib.antt:1:9"]));
    let shown = format!("src/Lib.antt:1:9: module `T`\n  defined at:  {file}:1:1\n");
    assert!(text.starts_with(&shown), "{text}");
    // a name inside a printed type: the bytes of that text at which it stands, and where it is declared
    let zero = &u[u.len() - 1]["hover"];
    // (`ℕ` and not `p.T.ℕ`: the file's header brings it)
    assert_eq!(zero["instantiated"], "ℕ", "{zero}");
    assert_eq!(zero["names"]["declared"], serde_json::json!([]), "{zero}");
    let files = json(&["tokens", "src/U.antt"])["files"].take();
    let [name] = &zero["names"]["instantiated"].as_array().expect("names")[..] else {
        panic!("one name: {zero}")
    };
    let file = files[name[2].as_u64().expect("a place") as usize].as_str();
    assert!(file.is_some_and(|f| f.ends_with("/src/T.antt")), "{files}");
    let numbers: Vec<_> = (name.as_array().expect("six numbers").iter())
        .map(|n| n.as_u64().expect("a number"))
        .collect();
    assert_eq!(
        (&numbers[..2], &numbers[3..]),
        (&[0, 3][..], &[1, 10, 11][..])
    );
    // a type past the display's cap: whole from `antt tokens`; from `antt info` its beginning, with the cut said
    // beside the text for a program and after it for a person (successors on a variable: on `z` they would be shown
    // in digits)
    let long = format!(
        "data N : Type 0 where\n  z : N\n  s : N → N\ndata P : N → Type 0 where\n  p : (n : N) → P n\nabbrev keep : (n : N) → P ({}n{}) → N\nkeep n x = z\n",
        "s (".repeat(1_500),
        ")".repeat(1_500)
    );
    common::write(dir.join("src/W.antt"), long).expect("written");
    let w = json(&["tokens", "src/W.antt"]);
    let x = (w["tokens"].as_array().expect("tokens").iter())
        .find(|t| t["token"]["text"] == "x")
        .expect("the binder");
    let spec = format!("src/W.antt:{}:{}", x["line"], x["column"]);
    let asked = json(&["info", "--json", &spec]);
    let text = |t: &serde_json::Value| t["hover"]["declared"].as_str().expect("a type").to_owned();
    assert_eq!(
        (
            &x["hover"]["cut"]["declared"],
            &asked["hover"]["cut"]["declared"]
        ),
        (&serde_json::Value::Null, &"display".into())
    );
    // (the printer writes a space where it stops)
    assert!(text(x).ends_with(")") && text(x).starts_with(text(&asked).trim_end()));
    assert!(text(&asked).len() <= 4096 && !text(&asked).contains("[cut"));
    assert!(said(&antt(&dir, &["info", &spec])).contains("…[cut: "));
    // under the caller's own bound: no longer than that, and said to be cut by it
    let limited = json(&["tokens", "--type-limit", "6000", "src/W.antt"]);
    let limited = (limited["tokens"].as_array().expect("tokens").iter())
        .find(|t| t["token"]["text"] == "x")
        .expect("the binder");
    assert_eq!(limited["hover"]["cut"]["declared"], "caller");
    assert!(text(&asked).len() < text(limited).len() && text(limited).len() <= 6000);
    // (a bound under what a display shows is a usage error)
    let refused = antt(&dir, &["tokens", "--type-limit", "100", "src/W.antt"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&refused.stderr)
            .contains("--type-limit takes a number of bytes, 4096 or more")
    );
    // a name of the prelude, whose text is compiled in: the text's name, and the place in it
    common::write(dir.join("src/Pre.antt"), "abbrev v : Unit {0}\nv = tt\n").expect("written");
    let v = listed("src/Pre.antt", "abbrev v Unit 0 v tt");
    let prelude = include_str!("../../antt-elab/prelude/Prim.antt");
    for (token, declared) in [(&v[2], "pub record Unit"), (&v[5], "abbrev pub tt {ℓ} :")] {
        let there = &token["definitions"][0];
        assert_eq!(there["file"], "prelude:Prim.antt", "{token}");
        assert_eq!(
            (&there["in"], &there["name"]),
            (&"prelude".into(), &"Prim.antt".into())
        );
        let line = there["line"].as_u64().expect("a line") as usize;
        assert!(
            prelude
                .lines()
                .nth(line - 1)
                .is_some_and(|l| l.starts_with(declared)),
            "{token}"
        );
    }
    // (the text form prints it as it prints a path)
    let text = said(&antt(&dir, &["info", "src/Pre.antt:2:5"]));
    let tt = &v[5]["definitions"][0];
    let place = format!(
        "  defined at:  prelude:Prim.antt:{}:{}\n",
        tt["line"], tt["column"]
    );
    assert!(text.contains(&place), "{text}");
    // a file that does not parse is still looked at; one that is not there is not
    common::write(dir.join("src/P.antt"), "t : (").expect("written");
    let unparsed = json(&["tokens", "src/P.antt"]);
    assert_eq!(
        unparsed["diagnostics"][0]["severity"], "error",
        "{unparsed}"
    );
    assert_eq!(
        antt(&dir, &["tokens", "src/None.antt"]).status.code(),
        Some(2)
    );
    // (the readers met words of each set, and sites in files and in the prelude)
    let [kinds, cuts, severities, in_files, in_the_prelude] = read.into_inner();
    assert!(
        kinds > 100 && cuts >= 2 && severities >= 1 && in_files > 50 && in_the_prelude >= 4,
        "{kinds} {cuts} {severities} {in_files} {in_the_prelude}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn asked_at_a_place_it_adds_that_places_blanks_to_what_the_editor_shows() {
    let dir = fresh("place");
    common::write(dir.join("T.antt"), TEXT).expect("written");
    let out = antt(&dir, &["info", "--json", "T.antt:9:18"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let j: serde_json::Value = json_of(&out);
    assert_eq!(j["token"]["text"], "idf");
    let blanks = j["fillings"]["blanks"].as_array().expect("blanks");
    assert_eq!(blanks.len(), 1, "{j}");
    assert_eq!(
        changed(TEXT, &j["fillings"]),
        TEXT.replace("(idf zero)", "(idf {A = ℕ} zero)")
    );
    // where nothing can be blank, nothing is elaborated for it
    let out = antt(&dir, &["info", "--json", "T.antt:9:3"]);
    let j: serde_json::Value = json_of(&out);
    assert_eq!(j["fillings"]["elaborations"], 0, "{j}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_step_limit_is_taken_and_holds_for_the_fillings() {
    let dir = fresh("limit");
    common::write(dir.join("T.antt"), TEXT).expect("written");
    // under a limit that no elaboration can keep, no declaration's elaboration ends: of the two
    // blanks the written one alone is known
    let out = antt(&dir, &["info", "--json", "--step-limit", "1", "T.antt"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let j: serde_json::Value = json_of(&out);
    let blanks = j["fillings"]["blanks"].as_array().expect("blanks");
    assert_eq!(blanks.len(), 1, "{j}");
    assert_eq!(
        (&blanks[0]["kind"], &blanks[0]["reason"]),
        (&"underscore".into(), &"unadmitted".into())
    );
    assert_eq!(j["fillings"]["edits"], serde_json::json!([]), "{j}");
    let out = antt(
        &dir,
        &["info", "--json", "--step-limit", "1000000", "T.antt"],
    );
    let j: serde_json::Value = json_of(&out);
    assert_eq!(changed(TEXT, &j["fillings"]), WRITTEN);
    let out = antt(&dir, &["info", "--step-limit", "none", "T.antt"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_that_cannot_be_asked_about_is_exit_2() {
    let dir = fresh("not");
    common::write(dir.join("C.core.antt"), "").expect("written");
    common::write(dir.join("P.antt"), "t : (\n").expect("written");
    for file in ["Absent.antt", "C.core.antt", "P.antt"] {
        let out = antt(&dir, &["info", file]);
        assert_eq!(out.status.code(), Some(2), "{file}: {out:?}");
        assert!(!out.stderr.is_empty(), "{file}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// The paths of all files under `dir`.
fn files_under(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.path() {
            p if p.is_dir() => out.append(&mut files_under(&p)),
            p => out.push(p.to_string_lossy().into_owned()),
        }
    }
    out
}

#[test]
fn an_answer_leaves_no_record_pack_in_the_cache() {
    let dir = fresh("packs");
    let put = |name: &str, text: &str| common::write(dir.join(name), text).expect("written");
    std::fs::create_dir_all(dir.join("src")).expect("a directory");
    put("antt-project.json", r#"{"name": "std"}"#);
    put(
        "src/Base.antt",
        "pub data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nabbrev pub idf : {A : Type 0} → A → A\nidf x = x\n",
    );
    put(
        "src/Top.antt",
        "from std.Base use ℕ, zero, idf\n\nabbrev pub t : ℕ\nt = idf zero\n",
    );
    let packs = || {
        let all = files_under(&dir.join("cache")).into_iter();
        let all = all.filter(|n| n.ends_with(".decls.oantt"));
        std::collections::BTreeSet::from_iter(all.map(|n| std::fs::read(n).expect("a pack")))
    };
    let o = antt(&dir, &["info", "src/Top.antt"]);
    assert!(said(&o).contains("is `ℕ`"), "{}", said(&o));
    assert!(packs().is_empty());
    // (a check does leave them, so the count sees what it is for)
    assert!(antt(&dir, &["check", "src/Top.antt"]).status.success());
    let left = packs();
    assert!(!left.is_empty());
    // (and an answer neither takes its groups from them nor moves them)
    assert_eq!(said(&antt(&dir, &["info", "src/Top.antt"])), said(&o));
    assert!(packs() == left);
    // (at a place the other declarations come from them, and no file moves)
    let all = || {
        Vec::from_iter(
            files_under(&dir.join("cache"))
                .iter()
                .flat_map(std::fs::read),
        )
    };
    let before = all();
    let at = |more: &[&str]| said(&antt(&dir, &[&["info", "src/Top.antt:4:5"], more].concat()));
    assert!(at(&[]).contains("is `ℕ`") && at(&[]) == at(&["--no-cache"]));
    assert!(all() == before);
    // (also behind its last name)
    put(
        "src/Top.antt",
        "from std.Base use ℕ, zero, idf\n\nabbrev pub t : ℕ\nt = idf (idf zero )\n",
    );
    assert!(said(&antt(&dir, &["info", "src/Top.antt:4:19"])).contains('ℕ'));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_whose_prefix_other_items_have_is_answered_over_a_cache() {
    let dir = fresh("below");
    let put = |name: &str, text: &str| common::write(dir.join(name), text).expect("written");
    std::fs::create_dir_all(dir.join("src")).expect("a directory");
    put("antt-project.json", r#"{"name": "lib"}"#);
    put(
        "src/N.antt",
        "pub data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\npub idf : {A : Type 0} → A → A\nidf x = x\n",
    );
    put(
        "src/Lib.antt",
        "mod N\nmod K\nfrom N use ℕ, zero, suc, idf\nt : ℕ\nt = idf zero\n\
         pub K : ℕ → ℕ\nK n = go n where\n  go : ℕ → ℕ\n  go zero = zero\n  go (suc m) = go m\n",
    );
    put(
        "src/K.antt",
        "from lib.N use ℕ, zero, idf\nfrom lib use K\nt : ℕ\nt = idf (K zero)\n",
    );
    for file in ["src/Lib.antt", "src/K.antt", "src/Lib.antt"] {
        let o = antt(&dir, &["info", file]);
        assert!(said(&o).contains("is `ℕ`"), "{o:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// `antt info FILE:LINE:COL-LINE:COL`: the type of the term in that stretch, as text and as JSON, and what is said of a stretch that is none.
#[test]
fn asked_of_a_stretch_it_gives_the_terms_type() {
    let dir = fresh("stretch");
    common::write(dir.join("T.antt"), TEXT).expect("written");
    // line 9 is `t = idf {A = _} (idf zero)`: the stretch holds the parentheses too, and ends before column 27
    let out = antt(&dir, &["info", "T.antt:9:17-9:27"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        said(&out),
        "T.antt:9:18-9:26: the term `idf zero`\n  type:        ℕ\n"
    );
    let out = antt(&dir, &["info", "--json", "T.antt:9:17-9:27"]);
    let j: serde_json::Value = json_of(&out);
    assert_eq!(
        (&j["line"], &j["column"], &j["term_ends"]),
        (
            &9.into(),
            &18.into(),
            &serde_json::json!({"line": 9, "column": 26})
        ),
        "{j}"
    );
    assert_eq!(j["hover"]["declared"], "ℕ", "{j}");
    assert_eq!(j["token"], serde_json::Value::Null, "{j}");
    assert!(j.get("fillings").is_none(), "{j}");
    // (an answer about a position has no such key)
    let at = said(&antt(&dir, &["info", "--json", "T.antt:9:18"]));
    let at: serde_json::Value = serde_json::from_str(&at).expect("one JSON object");
    assert!(at.get("term_ends").is_none(), "{at}");
    // one name answers as at a position, with its token and where it is defined
    let out = antt(&dir, &["info", "T.antt:9:18-9:21"]);
    assert!(
        said(&out).starts_with("T.antt:9:18-9:21: definition `idf`\n")
            && said(&out).contains("  defined at:  T.antt:5:12\n"),
        "{out:?}"
    );
    // no term holds a stretch over two declarations
    let out = antt(&dir, &["info", "T.antt:6:1-9:5"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        said(&out),
        "T.antt:6:1: no term that was elaborated holds this stretch\n"
    );
    for (spec, why) in [
        (
            "T.antt:9:20-9:18",
            "antt: the stretch ends before it begins\n",
        ),
        ("T.antt:9:18-99:1", "antt: T.antt has no line 99\n"),
        ("T.antt:9:18-0:1", "antt: LINE and COL are 1-based\n"),
    ] {
        let out = antt(&dir, &["info", spec]);
        assert_eq!(out.status.code(), Some(2), "{spec}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stderr), why, "{spec}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// What a place shares with an item's blocks is not counted: on a line, at an operator; behind the whole path it is.
#[test]
fn the_place_of_a_brace_goes_by_what_is_shared() {
    let dir = fresh("shared");
    for (text, filled) in [
        (
            "mod X (a : Type 1) where\n  mod Y {C : Type 2} (c : C) where\n    pub f : C\n    f = c\n\n  use Y (Type 0) as N\n",
            "is `Type 1`",
        ),
        (
            "mod _ (M : Type 1) where\n  infixl 5 ◌⊕◌\n  ◌⊕◌ : {A : Type 1} → A → A → A\n  x ⊕ y = x\n\n  t : M → M\n  t a = a ⊕ a\n",
            "is `M`",
        ),
        (
            "mod _ {A : Type 1} where\n  id : A → A\n  id x = x\n\n  t : A → Type 0 → Type 0\n  t a n = scratch.id n\n",
            "is `Type 0`",
        ),
        (
            "mod _ (M : Type 1) where\n  infixl 5 ◌⊕◌\n  ◌⊕◌ : {A : Type 2} → A → A → A\n  x ⊕ y = x\n\n  mod Z (q : Id _ (M ⊕ M) M → M) where\n    u : Type 1\n    u = M\n",
            "{A} of `◌⊕◌` is `Type 1`",
        ),
    ] {
        common::write(dir.join("Lib.antt"), text).expect("written");
        let words = said(&antt(&dir, &["info", "Lib.antt"]));
        assert!(
            words.contains(filled) && !words.contains("no text"),
            "{words}"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn no_text_begins_with_a_name_that_a_block_takes() {
    let dir = fresh("taken");
    let text = "mod K\nuse K as Q\n\nid : {A : Type 0} → A → A\nid x = x\n\nmod B where\n  mod Q where\n    pub data T : Type 0 where\n\n  g : scratch.K.T → scratch.K.T\n  g t = id t\n";
    common::write(dir.join("K.antt"), "pub data T : Type 0 where\n").expect("written");
    common::write(dir.join("Lib.antt"), text).expect("written");
    let words = said(&antt(&dir, &["info", "Lib.antt"]));
    assert!(words.contains("is `scratch.K.T`"), "{words}");
    std::fs::remove_dir_all(&dir).ok();
}

/// `U`, with the parts of `text` between `⟦` and `⟧` left out and what follows `⟦` up to `/` in their place, gets those parts back.
fn written_back(dir: &Path, text: &str) {
    let (mut asked, mut written) = (String::new(), String::new());
    for (k, part) in text.split(['⟦', '⟧']).enumerate() {
        let (short, long) = match k % 2 {
            0 => (part, part),
            _ => part.split_once('/').unwrap_or(("", part)),
        };
        asked.push_str(short);
        written.push_str(long);
    }
    let f = fillings_beside(dir, &asked);
    assert_eq!(changed(&asked, &f), written, "{f}");
}

const RENAMED: &str = "\
from scratch.T use ℕ
pub from scratch.T use idf as passed

infixl 6 ◌⊕◌
pub ◌⊕◌ : {A : Type 0} → A → A → A
a ⊕ b = a

pub data V : ℕ → Type 0 where
  nil : V ℕ.zero
  cons : {n : ℕ} → V n → V (ℕ.suc n)
";

/// The head of an application is what the name there means, however it is spelled.
#[test]
fn a_head_goes_by_what_its_name_means() {
    let dir = fresh("renamed");
    common::write(dir.join("W.antt"), RENAMED).expect("written");
    for (line, ty, body) in [
        ("from scratch.T use idf as i", "ℕ", "i⟦ {A = ℕ}⟧ zero"),
        ("from scratch.W use passed", "ℕ", "passed⟦ {A = ℕ}⟧ zero"),
        (
            "from scratch.W use passed\nmodule (p : Id ℕ (passed⟦ {A = ℕ}⟧ zero) zero)",
            "ℕ",
            "g\n  where\n    g : ℕ\n    g = passed⟦ {A = ℕ}⟧ zero",
        ),
        (
            "from scratch.W use ◌⊕◌ as plus",
            "ℕ",
            "plus⟦ {A = ℕ}⟧ zero zero",
        ),
        (
            "from scratch.W use ◌⊕◌ as ◌⊗◌, passed",
            "ℕ",
            "⟦◌⊗◌ {A = ℕ} (⟧passed⟦ {A = ℕ}⟧ zero⟦ ⊗/)⟧ ⟦(⟧passed⟦ {A = ℕ}⟧ zero⟦)⟧",
        ),
        (
            "use scratch.W as Q",
            "ℕ",
            "⟦Q.◌⊕◌ {A = ℕ} (⟧zero⟦ Q.⊕/)⟧ ⟦(⟧zero⟦)⟧",
        ),
        (
            "from scratch.W use V, nil, cons as snoc",
            "V (suc zero)",
            "snoc⟦ {n = zero}⟧ nil",
        ),
    ] {
        let text = format!("from scratch.T use ℕ, zero, suc\n{line}\n\nt : {ty}\nt = {body}\n");
        written_back(&dir, &text);
    }
    std::fs::remove_dir_all(&dir).ok();
}

const SETS: &str = "\
pub record C : Type 1 where
  pub v : Type 0

instance pub b : C
b = record { v = ⊥ }

pub instances S = (b)

pub mod Q (A : Type 0) ⦃c : C⦄ where
  pub val : Type 0
  val = c.v

pub mod R (A : Type 0) where
  pub same : A → A
  same x = x
";

/// A text that stands in no declaration is not blamed for another's failure, nor the others for its own.
#[test]
fn a_blank_of_a_line_is_judged_alone() {
    let dir = fresh("lines");
    common::write(dir.join("W.antt"), SETS).expect("written");
    let again = "b : Red\n  b = same⟦ {c = scratch.Cols.red}⟧ r\n";
    for text in [
        format!("from scratch.Cols use Red, r, same\n\nmod _ (p : Id ⟦_/Red⟧ r r) where\n  {again}"),
        "from scratch.W use S\n\nz : Type 0\nz = ⊥\n\nuse scratch.W.Q ⊥⟦ ⦃c = scratch.W.b⦄⟧ as I\n\nt : Id ⟦_/(Type 0)⟧ I.val I.val\nt = refl\n".into(),
        "from scratch.Cols use Is, Red, r, same\n\nmod _ (p : Id ⟦_/Red⟧ r r) where\n  data D : Type 0 where\n    d : Id ⟦_/Red⟧ r (same⟦ {c = scratch.Cols.red}⟧ r) → D\n".into(),
    ] {
        written_back(&dir, &text);
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// The term that a line gives counts for the definition that antt makes of it.
#[test]
fn what_a_line_gives_is_written_as_it_is() {
    let dir = fresh("given");
    common::write(dir.join("W.antt"), SETS).expect("written");
    let uses = "from scratch.W.R (Is red → ℕ) use same\n";
    let t = "t : (f : Is red → ℕ) → Id ⟦_/(Is red → ℕ)⟧ (same f) (same f)\n";
    let head = "from scratch.T use ℕ\nfrom scratch.Cols use Is, red\n";
    written_back(&dir, &format!("{head}{uses}{t}t f = refl\n"));
    let inside = format!("{head}mod _ (m : ℕ) where\n  {uses}  {t}  t f = refl\n");
    written_back(&dir, &inside);
    std::fs::remove_dir_all(&dir).ok();
}

/// Of several things that are wrong with a text the first is told; and a name that one place cannot write, another may.
#[test]
fn a_reason_is_the_blanks_own() {
    let dir = fresh("own-reason");
    let w = "from scratch.T use ℕ, zero, suc\n\nsg : ℕ → ℕ\nsg zero = zero\nsg (suc n) = suc (suc (sg n))\n\n\
             unfoldable pub x : ℕ → ℕ\nunfolding sg\nx n = suc (sg n)\n\npub pr : (m k : ℕ) → Id ℕ k (suc m) → ℕ\npr m k e = m\n";
    common::write(dir.join("W.antt"), w).expect("written");
    let u = "from scratch.T use ℕ, zero, suc\nfrom scratch.W use x, pr\n\nv : ℕ → ℕ\nunfolding x\nv n = pr _ (x n) refl\n";
    let f = fillings_beside(&dir, u);
    let why = f["blanks"][0]["message"].as_str().expect("a reason");
    assert!(why.contains("`sg`, which this file cannot name"), "{why}");
    let u = "from scratch.T use ℕ, suc\nfrom scratch.W use pr\n\nmod X where\n  g : ℕ → ℕ\n  g n = n\n\n  pub y : ℕ → ℕ\n  y n = suc (g n)\n\n  \
             i : ℕ → ℕ\n  unfolding y\n  i n = pr _ (y n) refl\n\no : ℕ → ℕ\nunfolding X.y\no n = pr _ (X.y n) refl\n";
    let f = fillings_beside(&dir, u);
    assert_eq!(f["blanks"][0]["text"], "(g n)", "{f}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A whole path is known of a library that is mounted by its interface.
#[test]
fn a_name_is_written_whole_over_an_interface() {
    let dir = fresh("interface");
    for (at, project, text) in [
        ("c", r#"{"name":"c"}"#, SETS),
        (
            "a",
            r#"{"name":"a","mounts":{"c":"../c.iantt"}}"#,
            "from c use S\n\nuse c.Q ⊥ as I\n\nmod W where\n  from c use b\n  use c.Q ⊥ as J\n",
        ),
    ] {
        std::fs::create_dir_all(dir.join(at).join("src")).expect("a directory");
        std::fs::write(dir.join(at).join("antt-project.json"), project).expect("written");
        std::fs::write(dir.join(at).join("src/Lib.antt"), text).expect("written");
    }
    assert!(antt(&dir, &["interface", "c", "c.iantt"]).status.success());
    let words = said(&antt(&dir.join("a"), &["info", "src/Lib.antt"]));
    assert_eq!(words.matches("is `c.b`").count(), 2, "{words}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A name that the file has for another item is written as a goal shows it, where a line renames it.
#[test]
fn a_renamed_name_in_a_solution_is_written_as_the_file_has_it() {
    let dir = fresh("renamed-within");
    let text = "from Prim.Axiom use Lem as Middle\n\nLem : Type 0\nLem = ⊥\n\nid : {A : Type 2} {a : A} → Id A a a → Id A a a\nid e = e\n\n\
                t : Id (Type 1) (Middle {0}) (Middle {0}) → Type 0\nt e = let y = id e in Lem\n";
    common::write(dir.join("Lib.antt"), text).expect("written");
    let words = said(&antt(&dir, &["info", "Lib.antt"]));
    assert!(words.contains("{a} of `id` is `Middle"), "{words}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A colon in a parent folder's name is part of `FILE`, not a position separator.
#[cfg(unix)] // (Windows forbids `:` in a folder name)
#[test]
fn a_colon_in_a_folder_name_is_part_of_the_file() {
    let dir = fresh("colon-path");
    let project = dir.join("proj:a b/λ:μ");
    std::fs::create_dir_all(&project).expect("a directory");
    common::scratch_project(&project);
    common::write(project.join("T.antt"), TEXT).expect("written");
    let file = "proj:a b/λ:μ/T.antt";

    let out = antt(&dir, &["info", "--no-cache", file]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(said(&out).contains(&format!("{file}:9:14: `_` is `ℕ`\n")));

    let out = antt(&dir, &["info", "--no-cache", "--json", file]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let j = json_of(&out);
    assert_eq!(j["file"], file, "{j}");
    assert_eq!(changed(TEXT, &j["fillings"]), WRITTEN, "{j}");

    let out = antt(&dir, &["info", "--no-cache", &format!("{file}:9:18")]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(said(&out).starts_with(&format!("{file}:9:18: definition `idf`\n")));

    let out = antt(&dir, &["info", "--no-cache", &format!("{file}:9:17-9:27")]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        said(&out),
        format!("{file}:9:18-9:26: the term `idf zero`\n  type:        ℕ\n")
    );

    for bad in [format!("{file}:3"), format!("{file}:x:y")] {
        let out = antt(&dir, &["info", "--no-cache", &bad]);
        assert_eq!(out.status.code(), Some(2), "{bad}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).starts_with(&format!(
            "antt: `{bad}` is none of FILE, FILE:LINE:COL and FILE:LINE:COL-LINE:COL"
        )));
    }

    std::fs::remove_dir_all(&dir).ok();
}
