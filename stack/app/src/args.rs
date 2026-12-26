// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The command line, as a `Command`. Pure: no disk, no socket.

use crate::complete::{SHELLS, Shell};

/// The port `serve` listens on when none is given.
pub const DEFAULT_PORT: u16 = 8000;

/// The folder `bundle` writes into, inside the app's folder, when no `--out` is given.
pub const DEFAULT_OUT: &str = "dist";

pub const USAGE: &str = "usage: app new NAME\n       app serve [DIR] [--port N]\n       app bundle [DIR] [--out OUT]\n       app package PROGRAM [--config FILE] [--out OUT] [--sign IDENTITY] [--dmg]\n       app package PROGRAM --deb|--rpm|--msi [--config FILE] [--out OUT]\n       app completions bash|zsh|fish\n       app doctor\n       app help";

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    New { name: String },
    Serve { dir: String, port: u16 },
    Bundle { dir: String, out: Option<String> },
    Package { program: String, config: String, out: String, sign: Option<String>, dmg: bool },
    Deb { program: String, config: String, out: String },
    Rpm { program: String, config: String, out: String },
    Msi { program: String, config: String, out: String },
    Completions { shell: Shell },
    Doctor,
    Help,
}

/// `args` without the program's own name.
pub fn parse(args: &[&str]) -> Result<Command, String> {
    let Some((&command, rest)) = args.split_first() else { return Ok(Command::Help) };
    match command {
        "help" | "--help" | "-h" => match rest {
            [] => Ok(Command::Help),
            [extra, ..] => Err(format!("unexpected {extra:?}")),
        },
        "doctor" => match rest {
            [] => Ok(Command::Doctor),
            [extra, ..] => Err(format!("unexpected {extra:?}")),
        },
        "new" => match rest {
            [name] if !name.starts_with('-') => Ok(Command::New { name: name.to_string() }),
            [] => Err("new needs the app's name".into()),
            [option] => Err(format!("unknown option {option:?}")),
            [_, extra, ..] => Err(format!("unexpected {extra:?}")),
        },
        "serve" => {
            let (dir, value) = folder_and_option(rest, "--port")?;
            let port = match value {
                None => DEFAULT_PORT,
                Some(text) => match text.parse::<u16>() {
                    Ok(port) if port > 0 => port,
                    _ => return Err(format!("--port takes 1 to 65535, not {text:?}")),
                },
            };
            Ok(Command::Serve { dir, port })
        }
        "bundle" => {
            let (dir, out) = folder_and_option(rest, "--out")?;
            Ok(Command::Bundle { dir, out })
        }
        "package" => package(rest),
        "completions" => match rest {
            [name] => match SHELLS.iter().find(|(known, _)| known == name) {
                Some(&(_, shell)) => Ok(Command::Completions { shell }),
                None => Err(format!("no completions for {name:?}")),
            },
            [] => Err("completions needs the shell's name".into()),
            [_, extra, ..] => Err(format!("unexpected {extra:?}")),
        },
        other => Err(format!("unknown command {other:?}")),
    }
}

/// One program and each option at most once, in any order.
fn package(words: &[&str]) -> Result<Command, String> {
    let (mut program, mut config, mut out, mut sign, mut dmg, mut kind) = (None, None, None, None, false, None);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        let slot = match word {
            "--dmg" if !dmg => {
                dmg = true;
                continue;
            }
            "--dmg" => return Err("--dmg given twice".into()),
            "--deb" | "--rpm" | "--msi" => match kind.replace(word) {
                None => continue,
                Some(before) if before == word => return Err(format!("{word} given twice")),
                Some(before) => return Err(format!("{before} and {word} make two packages: ask for one at a time")),
            },
            "--config" => &mut config,
            "--out" => &mut out,
            "--sign" => &mut sign,
            _ if word.starts_with('-') => return Err(format!("unknown option {word:?}")),
            _ if program.replace(word.to_string()).is_some() => return Err(format!("unexpected {word:?}")),
            _ => continue,
        };
        let Some(&given) = words.next() else { return Err(format!("{word} needs a value")) };
        if slot.replace(given.to_string()).is_some() {
            return Err(format!("{word} given twice"));
        }
    }
    let program = program.ok_or("package needs the built program")?;
    let config = config.unwrap_or_else(|| crate::package::DEFAULT_CONFIG.into());
    let out = out.unwrap_or_else(|| DEFAULT_OUT.into());
    match kind {
        None => Ok(Command::Package { program, config, out, sign, dmg }),
        Some(kind) if dmg || sign.is_some() => Err(format!("{kind} makes a Linux or Windows package; --dmg and --sign are for a macOS app")),
        Some("--deb") => Ok(Command::Deb { program, config, out }),
        Some("--rpm") => Ok(Command::Rpm { program, config, out }),
        Some(_) => Ok(Command::Msi { program, config, out }),
    }
}

/// An optional folder (`.` when missing) and at most one `option VALUE`, in either order.
fn folder_and_option(words: &[&str], option: &str) -> Result<(String, Option<String>), String> {
    let mut dir = None;
    let mut value = None;
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        if word == option {
            let Some(&given) = words.next() else { return Err(format!("{option} needs a value")) };
            if value.replace(given.to_string()).is_some() {
                return Err(format!("{option} given twice"));
            }
        } else if word.starts_with('-') {
            return Err(format!("unknown option {word:?}"));
        } else if dir.replace(word.to_string()).is_some() {
            return Err(format!("unexpected {word:?}"));
        }
    }
    Ok((dir.unwrap_or_else(|| ".".into()), value))
}
