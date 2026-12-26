// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! `antt-export [--step-limit N] [--part] -o OUT (FILE.core.antt… | [--natives] SRC)`: check the core files, in
//! the order given, or the library whose source root is the directory SRC, in one session made from sources
//! alone, and write what the kernel then holds (`docs/export-format.md`, section 7). Nothing is
//! written unless every file, or every module of the library, was admitted in full.
#![forbid(unsafe_code)]

use antt_elab::ast::ImplicitBinder;
use antt_elab::elab::Table;
use antt_elab::session::kernel::Decides;
use antt_export::part::Part;
use antt_terms::Globals;
use antt_terms::globals::{DefBody, ItemRef};
use antt_terms::store::Limits;
use antt_terms::syntax::{ConRef, SortRef};
use antt_text::copy::Referent;
use std::process::ExitCode;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str =
    "usage: antt-export [--step-limit N] [--part] -o OUT (FILE.core.antt… | [--natives] SRC)
       (SRC: the source root of a library, as its antt-project.json names it)";

/// A session to write, the words for its header, and the elaborator's table, if it made the session.
type Made = (Globals, String, Option<Table>);

/// Why there is no session to write: the exit status, and the words. The statuses are `antt`'s:
/// 1 something in the text is refused, 2 the command was called incorrectly, 3 nothing is refused and a limit was met.
type Failed = (u8, String);

/// The status where a session cannot be opened, as `antt` gives it.
fn unopened(why: &antt_terms::ReserveError) -> u8 {
    match why {
        antt_terms::ReserveError::TooLarge => 2,
        _ => 3,
    }
}

/// The core files, checked in the order given in one session.
fn of_core_files(files: &[String], limits: Limits) -> Result<Made, Failed> {
    let globals = Globals::try_with_limits(limits)
        .map_err(|e| (unopened(&e), format!("the session cannot be made: {e}")))?;
    let natives = globals.natives();
    let session = antt_elab::session::kernel::core_session_over(globals, natives);
    let mut session = session.map_err(|why| (2, why))?;
    for file in files {
        let text = std::fs::read_to_string(file).map_err(|e| (2, format!("{file}: {e}")))?;
        (session.load(&text)).map_err(|e| {
            use antt_text::FrontErrorKind::{Kernel, ResourceLimit};
            let at_a_limit = matches!(
                e.kind,
                ResourceLimit | Kernel(antt_terms::ErrorKind::ResourceLimit)
            );
            match at_a_limit {
                // (the words may name a flag of the `antt` command's that this command does not take)
                true => (
                    3,
                    format!(
                        "{file}: a limit was met: {e} (of the session's limits this command has a flag for the steps alone)"
                    ),
                ),
                false => (1, format!("{file}: refused: {e}")),
            }
        })?;
    }
    let made_by = format!(
        "core files checked in one session; files: {}",
        files.join(", ")
    );
    Ok((session.into_globals(), made_by, None))
}

/// The library whose source root is `src`, elaborated from source in one session as `antt check
/// --no-cache` does it, with the modules of its dependencies that its imports reach.
/// `out` is where the file will be written, and `steps` the step limit that was asked
/// for, which `limits` has too. With `natives` the project file may enable native extensions.
fn of_a_library(
    src: &str,
    out: &str,
    steps: Option<u64>,
    limits: Limits,
    natives: bool,
) -> Result<Made, Failed> {
    use antt_elab::project::{PROJECT_FILE, Project};
    use antt_elab::session::{CheckOptions, check_library};
    let project = Project::locate(std::path::Path::new(src))
        .map_err(|e| (2, e))?
        .ok_or_else(|| {
            let why = format!("no {PROJECT_FILE} in that directory or above it");
            (2, format!("{src}: {why} says what library it is"))
        })?;
    let here = std::fs::canonicalize(src).map_err(|e| (2, format!("{src}: {e}")))?;
    let is_here = |l: &antt_elab::project::Library| {
        l.src()
            .and_then(|src| std::fs::canonicalize(src).ok())
            .as_ref()
            == Some(&here)
    };
    let Some(library) = project.libraries.iter().position(is_here) else {
        let roots: Vec<String> = (project.libraries.iter())
            .filter_map(|l| Some(format!("{} ({})", l.src()?.display(), l.name)))
            .collect();
        let (file, roots) = (project.file.display(), roots.join(", "));
        return Err((
            2,
            format!("{src} is no library's source root; {file} has: {roots}"),
        ));
    };
    // (nothing that is there already is replaced, except an older export: [`in_the_way`]. So no source
    // can be written over. This keeps a NEW file from being put among the sources)
    for written in [out.to_string(), partial(out)] {
        for src in project.libraries.iter().filter_map(|l| l.src()) {
            let root = src.display().to_string();
            if is_under(&written, &root) {
                let why = "would be written among the sources of the project's libraries";
                return Err((2, format!("{written} {why}, under {root}")));
            }
        }
    }
    // (no cache, no holes, and no native extension but those of the project file, if the flag allows them)
    let mut options = CheckOptions::under(limits);
    if natives {
        use antt_terms::native::{NativeRegistry, NativeSet};
        options.natives = NativeSet::none_of(NativeRegistry::new(antt_native::ALL));
    } else if !project.native_extensions.is_empty() {
        let file = project.file.display();
        return Err((
            2,
            format!("give --natives: {file} enables native extensions"),
        ));
    }
    antt_elab::session::natives_of(options.natives, Some(&project)).map_err(|why| (2, why))?;
    let checked = check_library(&project, library, options).map_err(|e| {
        use antt_elab::session::LibraryNotChecked::{Refused, Unlisted};
        let status = match &e {
            Unlisted(_) => 2,
            Refused(_, antt_elab::session::SessionRefused::Arena(refused)) => {
                unopened(&refused.why)
            }
            Refused(_, antt_elab::session::SessionRefused::NotApart(_)) => 2,
        };
        (status, e.to_string())
    })?;
    let name = &project.libraries[library].name;
    let own = checked.own_modules().count();
    if own == 0 && checked.unusable.is_empty() {
        return Err((2, format!("the library {name} has no module under {src}")));
    }
    // (an axiom is no refusal: the file says of each item how it was admitted, and of the session that it is not clean)
    use antt_elab::session::Verdict;
    let verdict = Verdict::of_file(&[], None, &checked.modules);
    let admitted = checked.unusable.is_empty()
        && matches!(verdict, Verdict::Accepted | Verdict::AcceptedWithAxioms);
    if !admitted {
        let stands = |m: &&antt_elab::session::ModuleReport| {
            matches!(m.verdict(), Verdict::Accepted | Verdict::AcceptedWithAxioms)
        };
        let refused: Vec<&str> = (checked.modules.iter().filter(|m| !stands(m)))
            .map(|m| m.name.as_str())
            .collect();
        let directory = project.file.parent().unwrap_or(&here).display().to_string();
        let mut why = format!(
            "the library {name}, with what it imports from its dependencies, is not admitted in full. For the errors: antt check --no-cache {}'{}'.",
            steps.map_or(String::new(), |n| format!("--step-limit {n} ")),
            directory.replace('\'', "'\\''")
        );
        if let Some(first) = refused
            .get(..refused.len().min(10))
            .filter(|f| !f.is_empty())
        {
            why += &format!(" The modules with errors: {}", first.join(", "));
            why += &match refused.len() - first.len() {
                0 => ".".to_string(),
                more => format!(", and {more} more."),
            };
        }
        if !checked.unusable.is_empty() {
            why += &format!(
                " Files under {src} that are no module: {}.",
                checked.unusable.len()
            );
        }
        // (as `antt check` of the project's folder: a file that is no module is refused)
        let status = match verdict {
            _ if !checked.unusable.is_empty() => 1,
            Verdict::RejectedUser
            | Verdict::Accepted
            | Verdict::AcceptedWithAxioms
            | Verdict::AcceptedWithHoles => 1,
            Verdict::NoModule => 2,
            Verdict::RejectedElaboratorBug
            | Verdict::OutOfMemory
            | Verdict::OutOfStack
            | Verdict::MemoryLimit
            | Verdict::StepLimit
            | Verdict::BodyNotHanded => 3,
        };
        return Err((status, why));
    }
    // (those options let in no item on trust, no native extension without --natives, and no definition with no body but the axioms that the run lists and
    // the two that are built in)
    let trust = checked.globals.trust_report();
    let mut assumed: Vec<String> = trust.assumed.iter().map(|name| name.to_string()).collect();
    // (the kernel still holds the items of a module that the run opened and then had no use for, and they are written too)
    let idle = antt_elab::session::axioms_of(&checked.opened_for_nothing);
    let mut listed: Vec<String> = (checked.axioms().iter().chain(&idle))
        .map(|a| a.whole_name())
        .chain(antt_elab::session::BUILT_IN_AXIOMS.map(String::from))
        .collect();
    assumed.sort();
    listed.sort();
    assert!(
        assumed == listed
            && trust.on_trust.is_empty()
            && (natives || trust.native_extensions.is_empty()),
        "a fault in antt-export: what the session of the library {name} holds unchecked is not exactly the axioms that its check lists"
    );
    let of_dependencies = checked.modules.len() - own;
    let made_by = format!(
        "the library {name}, elaborated from source in one session; modules of its own: {own}; of \
         its dependencies: {of_dependencies}; source root: {src}"
    );
    Ok((checked.globals, made_by, Some(checked.table)))
}

/// A line for each sealed constant that is marked `unfoldable` and each `pub` bundle, in the order of their names. The mark is
/// on the elaborator's row: the kernel does not hold it.
fn unfoldable(g: &Globals, table: &Table) -> Vec<String> {
    let marked = |item| match item {
        ItemRef::Def(d) => {
            let (row, def) = (table.filled(table.row_of_definition(d)?)?, g.def(d)?);
            let bundle = matches!(def.body, DefBody::Symbol(_)) && !row.private;
            (bundle || row.unfoldable && def.body == DefBody::Sealed).then_some(def)
        }
        _ => None,
    };
    let sealed = g.item_refs().filter_map(marked);
    let names: std::collections::BTreeSet<&str> = sealed.map(|d| &*d.name).collect();
    (names.iter().map(|name| format!("unfoldable {name}"))).collect()
}

/// The marks of `item`'s signatures: which of their leading binders are implicit (1) or instances (2). Empty if none is.
fn signature_marks(g: &Globals, table: &Table, item: ItemRef) -> Vec<u8> {
    let signatures = match item {
        ItemRef::Def(d) => vec![Referent::Def(d)],
        ItemRef::Record(r) => vec![Referent::Record(r)],
        ItemRef::Data(data) => {
            let declared = g.data(data).expect("an item of the session");
            let sorts = (0..declared.sorts.len() as u32).map(|sort| SortRef { data, sort });
            let cons = (0..declared.cons.len() as u32).map(|con| ConRef { data, con });
            Vec::from_iter(sorts.map(Referent::Sort).chain(cons.map(Referent::Con)))
        }
    };
    let (mut out, mut any) = (Vec::new(), false);
    for signature in signatures {
        let row = table.row_of_item(signature).and_then(|it| table.filled(it));
        let binders = row.map_or(&[][..], |it| &it.telescope);
        let mark =
            |it: &Option<ImplicitBinder>| it.as_ref().map_or(0, |it| 1 + u8::from(it.instance));
        out.extend((binders.len() as u32).to_le_bytes());
        out.extend(binders.iter().map(mark));
        any |= binders.iter().any(Option::is_some);
    }
    if any { out } else { Vec::new() }
}

/// OUT, the step limit, the files, and whether `--natives` and `--part` are given.
type Asked = (String, Option<u64>, Vec<String>, [bool; 2]);

/// What the command line asks for, or what is wrong with it.
fn arguments(args: Vec<String>) -> Result<Asked, String> {
    let (mut out, mut steps, mut files) = (None, None, Vec::new());
    let (mut natives, mut part) = (false, false);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut value = |slot: &mut Option<String>| match (slot.is_some(), args.next()) {
            (true, _) => Err(format!("{a} is given twice")),
            (false, None) => Err(format!("{a} is the last word: it takes a value")),
            (false, Some(v)) if v.is_empty() => Err(format!("the value of {a} is empty")),
            (false, Some(v)) if v.starts_with('-') => Err(format!(
                "{a} takes a value, and {v} looks like a flag (a file whose name begins with - is given as ./{v})"
            )),
            (false, Some(v)) => {
                *slot = Some(v);
                Ok(())
            }
        };
        match a.as_str() {
            "-o" => value(&mut out)?,
            "--step-limit" => value(&mut steps)?,
            "--natives" => natives = true,
            "--part" => part = true,
            _ if a.starts_with('-') => {
                return Err(format!(
                    "{a} is no flag of this command (a file whose name begins with - is given as ./{a})"
                ));
            }
            _ => files.push(a),
        }
    }
    let steps = match steps {
        None => None,
        Some(s) => Some(s.parse::<u64>().ok().filter(|&n| n > 0).ok_or_else(|| {
            format!("--step-limit takes a whole number from 1 to 2⁶⁴ − 1, but got {s}")
        })?),
    };
    let out = out.ok_or("no -o OUT: where the file is to be written")?;
    if files.is_empty() {
        return Err("nothing to check: give core files, or a library's source root".into());
    }
    if files.len() > 1
        && let Some(dir) = files.iter().find(|f| std::path::Path::new(f).is_dir())
    {
        return Err(format!(
            "{dir} is a directory: a library's source root is given alone"
        ));
    }
    if let Some(odd) = files.iter().find(|f| f.contains(char::is_control)) {
        return Err(format!(
            "{odd:?} holds a control character, and would break the header's lines"
        ));
    }
    if natives && !std::path::Path::new(&files[0]).is_dir() && !names_a_project_file(&files[0]) {
        return Err("--natives goes with a library's source root".into());
    }
    if out.ends_with('/') {
        return Err(format!("{out} names a directory: OUT is a file"));
    }
    let directory = std::path::Path::new(&out)
        .parent()
        .filter(|d| !d.as_os_str().is_empty());
    if let Some(d) = directory.filter(|d| !d.is_dir()) {
        return Err(format!(
            "{out} cannot be written: {} is no directory",
            d.display()
        ));
    }
    if names_a_project_file(&out) {
        return Err(format!(
            "{out} is a project file's name, and antt would read it as one: give another OUT"
        ));
    }
    if let Some(why) = [out.clone(), partial(&out)]
        .iter()
        .find_map(|w| in_the_way(w, &out))
    {
        return Err(why);
    }
    Ok((out, steps, files, [natives, part]))
}

/// Whether `path` is spelled as a project file is.
fn names_a_project_file(path: &str) -> bool {
    let name = std::path::Path::new(path).file_name();
    name.is_some_and(|n| n == antt_elab::project::PROJECT_FILE)
}

/// Where the bytes go before they are moved onto OUT.
fn partial(out: &str) -> String {
    format!("{out}.partial")
}

/// Whether `written` would stand in the directory `dir` or below it.
fn is_under(written: &str, dir: &str) -> bool {
    let parent = std::path::Path::new(written)
        .parent()
        .filter(|d| !d.as_os_str().is_empty());
    let parent = std::fs::canonicalize(parent.unwrap_or(std::path::Path::new(".")));
    match (parent, std::fs::canonicalize(dir)) {
        (Ok(parent), Ok(dir)) => dir.is_dir() && parent.starts_with(dir),
        _ => false,
    }
}

/// Why `written` (OUT, or OUT.partial) may not be written, if something stands there that does not look
/// like this command's work. THE COMMAND REPLACES NOTHING BUT ITS OWN OUTPUT: a name has to be free,
/// or that of a regular file that begins as an export does. Nothing that antt takes as a source
/// begins so: it refuses the first byte in a text, and takes nothing from a file that is no text.
/// So the command cannot write over a source, by whatever road it comes to read it, nor through a
/// symbolic link, nor over anything else of the user's.
fn in_the_way(written: &str, out: &str) -> Option<String> {
    use std::io::Read;
    let meta = match std::fs::symlink_metadata(written) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return Some(format!("{written}: {e}")),
    };
    // (the first str: its length in eight bytes, 19 or for a part 27, then the words up to the version)
    let begins = b"\0\0\0\0\0\0\0antt stored items ";
    let mut first = Vec::new();
    let ours = meta.file_type().is_file()
        && std::fs::File::open(written)
            .and_then(|f| f.take(1 + begins.len() as u64).read_to_end(&mut first))
            .is_ok()
        && matches!(first.split_first(), Some((19 | 27, rest)) if rest == begins);
    (!ours).then(|| {
        let why = match written == out {
            true => String::new(),
            false => format!(" (the export is written there, then moved onto {out})"),
        };
        format!(
            "{written} is there already{why}, and is no regular file that begins as an export \
             does: antt-export replaces nothing else. Give another OUT, or remove it if it is \
             not wanted"
        )
    })
}

fn main() -> ExitCode {
    use antt_terms::store::ResourceLimitExceeded;
    // A limit of the session that is met outside any item's check (the arena of terms is full)
    // unwinds with the kernel's own payload, which no front door catches: said here, in the
    // kernel's words, and not as a panic
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !info.payload().is::<ResourceLimitExceeded>() {
            hook(info);
        }
    }));
    match std::panic::catch_unwind(run) {
        Ok(status) => status,
        Err(payload) => match payload.downcast_ref::<ResourceLimitExceeded>() {
            Some(limit) => {
                let limit = antt_text::words::for_the_command(limit);
                eprintln!("antt-export: nothing is written: {limit}");
                eprintln!(
                    "antt-export: (of the session's limits this command has a flag for the steps \
                     alone)"
                );
                ExitCode::from(3)
            }
            None => std::panic::resume_unwind(payload),
        },
    }
}

/// The command proper ([`main`] wraps it).
fn run() -> ExitCode {
    let words: Option<Vec<String>> = (std::env::args_os().skip(1))
        .map(|w| w.into_string().ok())
        .collect();
    let asked = words.ok_or("a word of the command line is not UTF-8".to_string());
    let (out, steps, files, [natives, part]) = match asked.and_then(arguments) {
        Ok(asked) => asked,
        Err(why) => {
            eprintln!("antt-export: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let ended = antt_terms::try_with_large_stack(move |stack| {
        let fail = |status: u8, why: String| {
            eprintln!("antt-export: {why}");
            ExitCode::from(status)
        };
        // (the arena that the `antt` command takes by default)
        let mut limits = Limits::on(stack);
        if let Some(n) = steps {
            limits = limits.with_max_steps(n);
        }
        let session = match &files[..] {
            // (the project file itself is no source root: said with the list of those it has)
            [src] if std::path::Path::new(src).is_dir() || names_a_project_file(src) => {
                of_a_library(src, &out, steps, limits, natives)
            }
            files => of_core_files(files, limits),
        };
        let (g, what, table) = match session {
            Ok(session) => session,
            Err((status @ (1 | 3), why)) => {
                return fail(status, format!("{out} is not written: {why}"));
            }
            Err((status, why)) => return fail(status, why),
        };
        let mut made_by = format!(
            "antt-export: {what}; no cache; step limit: {}",
            steps.map_or("the kernel's default".to_string(), |n| n.to_string()),
        );
        // (a part's writer adds the lines on native extensions itself)
        let natives = antt_export::lister::natives(&g)
            .into_iter()
            .filter(|_| !part);
        let lines = natives.chain(table.iter().flat_map(|table| unfoldable(&g, table)));
        made_by.extend(lines.map(|line| format!("\n{line}")));
        // the first half alone: the second, from the last ".bid-" or ".unidentified-" on, is this
        // executable's own identity, which no other program of the same build shares
        let build = antt_elab::artifact::kernel_build();
        let marks = [".bid-", ".unidentified-"];
        let own = marks.iter().filter_map(|m| build.rfind(m)).max();
        let header = antt_export::file::Header {
            build: &build[..own.unwrap_or(build.len())],
            made_by: &made_by,
        };
        let bytes = match part {
            true => {
                let said = |it| {
                    table
                        .as_ref()
                        .map_or(Vec::new(), |t| signature_marks(&g, t, it))
                };
                let (all, mut bytes) = (Vec::from_iter(g.item_refs()), Vec::new());
                // (neither kind of session lets in a hole, so what has no body is an axiom)
                (Part::of(&g, &all, &|_| true).expect("made from sources, it has each body"))
                    .write(&header, &said, &mut bytes)
                    .expect("memory takes it");
                bytes
            }
            false => match antt_export::file::write_under::<Decides>(&g, &header) {
                Ok(bytes) => bytes,
                Err(name) => {
                    return fail(
                        1,
                        format!(
                            "{out} is not written: the definition {name} has no body to export"
                        ),
                    );
                }
            },
        };
        // whole or not at all: written to OUT.partial, which is then moved onto OUT. (What bears
        // either name is this command's own, or nothing: [`in_the_way`]. An older OUT.partial is
        // removed and the file made anew)
        let beside = partial(&out);
        // (looked at again: the check may have taken a while, and something may stand there now)
        if let Some(why) = [&out, &beside].iter().find_map(|w| in_the_way(w, &out)) {
            return fail(2, why);
        }
        match std::fs::remove_file(&beside) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                let why = format!("the export is written to {beside}, then moved onto {out}");
                return fail(2, format!("{why}; {beside} cannot be cleared for it: {e}"));
            }
            _ => {}
        }
        let anew = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&beside);
        if let Err(e) = anew.and_then(|mut f| std::io::Write::write_all(&mut f, &bytes)) {
            // (what someone else has just made there is not this command's to remove)
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                let _ = std::fs::remove_file(&beside);
            }
            return fail(
                2,
                format!("{beside}, which would then be moved onto {out}: {e}"),
            );
        }
        if let Err(e) = std::fs::rename(&beside, &out) {
            let _ = std::fs::remove_file(&beside);
            return fail(2, format!("{out}: {e}"));
        }
        println!(
            "antt-export: {out}: {} items, {} bytes; the kernel's trust report is {}",
            antt_export::lister::list(&g).len(),
            bytes.len(),
            match antt_export::lister::session_byte::<Decides>(&g) {
                _ if part => "not in a part",
                1 => "clean",
                _ => "NOT clean",
            }
        );
        ExitCode::SUCCESS
    });
    ended.unwrap_or_else(|why| {
        let gib = antt_terms::STACK_BYTES >> 30;
        eprintln!(
            "antt-export: nothing is written: raise the address-space limit (ulimit -v): the working \
             thread reserves {gib} GiB for its stack and cannot be started: {why}"
        );
        ExitCode::from(3)
    })
}
