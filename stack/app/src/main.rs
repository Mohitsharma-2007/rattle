// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//! `app new NAME`, `app serve [DIR] [--port N]`, `app bundle [DIR] [--out
//! OUT]`: creates, serves and bundles a web app; `app package PROGRAM` makes a
//! macOS app, with `--deb` or `--rpm` a Linux package, or with `--msi` a
//! Windows one; `app doctor` looks for the tools a build needs (the library
//! explains each). `app completions SHELL` prints the script that completes
//! these in a shell.

use std::path::Path;

use app::args::{self, Command};

fn fail(message: String) -> ! {
    eprintln!("app: {message}");
    std::process::exit(1);
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let command = args::parse(&words).unwrap_or_else(|e| {
        eprintln!("app: {e}\n{}", args::USAGE);
        std::process::exit(2);
    });
    match command {
        Command::Help => println!("{}", args::USAGE),
        Command::Completions { shell } => print!("{}", app::complete::script(shell)),
        Command::Doctor => {
            let findings = app::run::doctor().unwrap_or_else(|e| fail(e));
            print!("{}", app::doctor::report(&findings));
            if !app::doctor::healthy(&findings) {
                std::process::exit(1);
            }
        }
        Command::New { name } => {
            let folder = app::run::create(Path::new("."), &name).unwrap_or_else(|e| fail(format!("{name}: {e}")));
            println!("created {}; next: app serve {name}", folder.display());
        }
        Command::Serve { dir, port } => {
            if let Err(e) = app::run::serve(Path::new(&dir), port) {
                fail(format!("{dir}: {e}"));
            }
        }
        Command::Package { program, config, out, sign, dmg } => {
            let ask = app::run::Package {
                program: Path::new(&program),
                config: Path::new(&config),
                out: Path::new(&out),
                sign: sign.as_deref(),
                dmg,
            };
            let made = app::run::package(&ask).unwrap_or_else(|e| fail(e));
            for path in [Some(&made.app), made.dmg.as_ref()].into_iter().flatten() {
                println!("wrote {}", path.display());
            }
            if !made.signed {
                println!("not signed: that needs macOS, and Macs with Apple silicon run only signed programs");
            }
        }
        Command::Deb { program, config, out } => {
            let made = app::run::deb(Path::new(&program), Path::new(&config), Path::new(&out)).unwrap_or_else(|e| fail(e));
            println!("wrote {}", made.display());
        }
        Command::Rpm { program, config, out } => {
            let made = app::run::rpm(Path::new(&program), Path::new(&config), Path::new(&out)).unwrap_or_else(|e| fail(e));
            println!("wrote {}", made.display());
        }
        Command::Msi { program, config, out } => {
            let made = app::run::msi(Path::new(&program), Path::new(&config), Path::new(&out)).unwrap_or_else(|e| fail(e));
            println!("wrote {}", made.display());
        }
        Command::Bundle { dir, out } => {
            let bundled = app::run::bundle(Path::new(&dir), out.as_deref().map(Path::new)).unwrap_or_else(|e| fail(e));
            for page in &bundled.pages {
                println!("{page}");
            }
            for (name, hashed) in bundled.manifest.iter() {
                println!("assets/{name} assets/{hashed}");
            }
            println!("wrote {}", bundled.out.display());
        }
    }
}
