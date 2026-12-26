// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The scripts that let a shell complete the command line (issue #1161). All
//! three come from COMMANDS, which the tests hold against `args::parse`. Pure.

/// A shell that has a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

/// Each shell by the name that `app completions` takes.
pub const SHELLS: &[(&str, Shell)] = &[("bash", Shell::Bash), ("zsh", Shell::Zsh), ("fish", Shell::Fish)];

/// What can stand in a place of the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    /// Nothing more is taken.
    Nothing,
    /// Only the user knows it, so a shell offers nothing. This is what to call it.
    Free(&'static str),
    Folder,
    /// A file or a folder.
    File,
    Shell,
}

pub struct Command {
    pub name: &'static str,
    pub about: &'static str,
    pub takes: Value,
    /// Each option with what it takes and what it is for.
    pub options: &'static [(&'static str, Value, &'static str)],
}

/// Every command of `args::USAGE`, in its order. No text here has a quote, a colon or a bracket, which
/// the scripts would have to escape.
pub const COMMANDS: &[Command] = &[
    Command { name: "new", about: "write a new app", takes: Value::Free("name"), options: &[] },
    Command {
        name: "serve",
        about: "serve an app while you change it",
        takes: Value::Folder,
        options: &[("--port", Value::Free("port"), "the port to listen on")],
    },
    Command {
        name: "bundle",
        about: "write the files to put on a host",
        takes: Value::Folder,
        options: &[("--out", Value::Folder, "the folder to write")],
    },
    Command {
        name: "package",
        about: "make a built program into a macOS app or a Linux or Windows package",
        takes: Value::File,
        options: &[
            ("--config", Value::File, "the settings file"),
            ("--out", Value::Folder, "the folder to write"),
            ("--sign", Value::Free("identity"), "the identity to sign with"),
            ("--dmg", Value::Nothing, "also write a disk image"),
            ("--deb", Value::Nothing, "make a package for Debian and Ubuntu instead"),
            ("--rpm", Value::Nothing, "make a package for Fedora and openSUSE instead"),
            ("--msi", Value::Nothing, "make a package for Windows instead"),
        ],
    },
    Command {
        name: "completions",
        about: "print the script that completes this command in a shell",
        takes: Value::Shell,
        options: &[],
    },
    Command { name: "doctor", about: "look for the tools a build needs", takes: Value::Nothing, options: &[] },
    Command { name: "help", about: "say how to call this", takes: Value::Nothing, options: &[] },
];

/// The script for `shell`.
pub fn script(shell: Shell) -> String {
    match shell {
        Shell::Bash => bash(),
        Shell::Zsh => zsh(),
        Shell::Fish => fish(),
    }
}

fn joined(words: impl Iterator<Item = &'static str>) -> String {
    words.collect::<Vec<_>>().join(" ")
}

fn shells() -> String {
    joined(SHELLS.iter().map(|&(name, _)| name))
}

/// It runs in bash 3.2 too, which macOS has. That one has no `compopt`, so a folder's name is quoted here.
fn bash() -> String {
    let mut cases = String::new();
    for command in COMMANDS {
        let name = command.name;
        for &(option, value, _) in command.options {
            // A flag takes nothing, so what follows it is a word like any other.
            if value != Value::Nothing {
                cases.push_str(&format!("        {name}:*:{option}) {} ;;\n", bash_value(value)));
            }
        }
        if !command.options.is_empty() {
            let options = joined(command.options.iter().map(|&(option, _, _)| option));
            cases.push_str(&format!("        {name}:-*:*) _app_words '{options}' ;;\n"));
        }
        cases.push_str(&format!("        {name}:*:*) {} ;;\n", bash_value(command.takes)));
    }
    let commands = joined(COMMANDS.iter().map(|command| command.name));
    format!(
        r#"# Completes `app` in bash. Written by `app completions bash`.
_app_words() {{
    COMPREPLY=($(compgen -W "$1" -- "$word"))
}}
_app_files() {{
    local file raw=1
    compopt -o filenames 2>/dev/null || raw=
    while IFS= read -r file; do
        [ -n "$raw" ] || printf -v file %q "$file"
        COMPREPLY+=("$file")
    done < <(compgen -f -- "$word")
}}
_app_folders() {{
    local folder raw=1
    compopt -o filenames 2>/dev/null || raw=
    while IFS= read -r folder; do
        [ -n "$raw" ] || printf -v folder %q "$folder"
        COMPREPLY+=("$folder")
    done < <(compgen -d -- "$word")
}}
_app() {{
    local word=${{COMP_WORDS[COMP_CWORD]}}
    COMPREPLY=()
    if [ "$COMP_CWORD" -eq 1 ]; then
        _app_words '{commands}'
        return
    fi
    case ${{COMP_WORDS[1]}}:$word:${{COMP_WORDS[COMP_CWORD - 1]}} in
{cases}    esac
}}
complete -F _app app
"#
    )
}

fn bash_value(value: Value) -> String {
    match value {
        Value::Nothing | Value::Free(_) => ":".into(),
        Value::Folder => "_app_folders".into(),
        Value::File => "_app_files".into(),
        Value::Shell => format!("_app_words '{}'", shells()),
    }
}

/// It can be sourced, or be a file `_app` in a folder of `$fpath`.
fn zsh() -> String {
    let (mut commands, mut cases) = (String::new(), String::new());
    for command in COMMANDS {
        commands.push_str(&format!("            '{}:{}'\n", command.name, command.about));
        let mut words = String::new();
        for &(option, value, about) in command.options {
            words.push_str(&format!(" '{option}[{about}]{}'", zsh_value(value)));
        }
        if command.takes != Value::Nothing {
            words.push_str(&format!(" '1{}'", zsh_value(command.takes)));
        }
        if !words.is_empty() {
            cases.push_str(&format!("        {}) _arguments{words} ;;\n", command.name));
        }
    }
    format!(
        r#"#compdef app
# Completes `app` in zsh. Written by `app completions zsh`.
_app() {{
    if (( CURRENT == 2 )); then
        local -a commands=(
{commands}        )
        _describe command commands
        return
    fi
    shift words
    (( CURRENT-- ))
    case $words[1] in
{cases}    esac
}}
if [ "$funcstack[1]" = _app ]; then
    _app "$@"
else
    compdef _app app
fi
"#
    )
}

fn zsh_value(value: Value) -> String {
    match value {
        Value::Nothing => String::new(),
        Value::Free(name) => format!(":{name}: "),
        Value::Folder => ":folder:_files -/".into(),
        Value::File => ":file:_files".into(),
        Value::Shell => format!(":shell:({})", shells()),
    }
}

fn fish() -> String {
    let mut text = String::from("# Completes `app` in fish. Written by `app completions fish`.\ncomplete -c app -f\n");
    for command in COMMANDS {
        let Command { name, about, .. } = command;
        text.push_str(&format!("complete -c app -n __fish_use_subcommand -a {name} -d '{about}'\n"));
        let there = format!("complete -c app -n '__fish_seen_subcommand_from {name}'");
        if let Some(words) = fish_value(command.takes) {
            text.push_str(&format!("{there} -a '{words}'\n"));
        }
        for &(option, value, about) in command.options {
            let words = fish_value(value).map(|words| format!(" -a '{words}'")).unwrap_or_default();
            // `-x` makes the option take a value; a flag has none.
            let takes = if value == Value::Nothing { "" } else { " -x" };
            text.push_str(&format!("{there} -l {}{takes}{words} -d '{about}'\n", option.trim_start_matches('-')));
        }
    }
    text
}

fn fish_value(value: Value) -> Option<String> {
    match value {
        Value::Nothing | Value::Free(_) => None,
        Value::Folder => Some("(__fish_complete_directories)".into()),
        Value::File => Some("(__fish_complete_path)".into()),
        Value::Shell => Some(shells()),
    }
}
