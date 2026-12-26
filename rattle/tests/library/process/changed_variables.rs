// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

// `set_var` and `remove_var`. The test starts it with `REPLACED=old` and `REMOVED=old`.

use std::env;
use std::ffi::OsString;
use std::thread;

fn set(name: &str, value: &str) {
    // SAFETY: no foreign code in this program reads the environment.
    unsafe { env::set_var(name, value) }
}

fn remove(name: &str) {
    // SAFETY: as in `set`.
    unsafe { env::remove_var(name) }
}

/// The values of every variable with this name, as `vars` lists them.
fn listed(name: &str) -> Vec<String> {
    env::vars().filter(|it| it.0 == name).map(|it| it.1).collect()
}

fn show(name: &str) {
    println!("{name}: {:?} {:?}", env::var(name), listed(name));
}

fn main() {
    show("REPLACED");
    let before = env::vars_os();
    set("REPLACED", "new");
    show("REPLACED");
    set("REPLACED", "");
    show("REPLACED");
    println!("{:?}", before.filter(|it| it.0 == "REPLACED").collect::<Vec<_>>());

    remove("REMOVED");
    show("REMOVED");
    remove("REMOVED");
    remove("NEVER_SET");
    show("NEVER_SET");
    set("REMOVED", "again");
    show("REMOVED");

    set("ADDED", "a=b");
    show("ADDED");
    let last = env::vars().last();
    println!("{last:?}");
    unsafe { env::set_var(OsString::from("ADDED"), String::from("é")) };
    show("ADDED");
    set("ADDE", "shorter");
    show("ADDED");
    show("ADDE");

    set("TMPDIR", "/of/this/test");
    println!("{:?}", env::temp_dir());

    // Each thread changes a variable of its own and one that they share.
    let threads: Vec<_> = (0..4)
        .map(|index| {
            thread::spawn(move || {
                let name = format!("OF_{index}");
                for count in 0..50 {
                    set(&name, &count.to_string());
                    set("SHARED", &index.to_string());
                    assert_eq!(env::var(&name), Ok(count.to_string()));
                    assert_eq!(env::var("SHARED").unwrap().len(), 1);
                }
            })
        })
        .collect();
    for it in threads {
        it.join().unwrap();
    }
    for index in 0..4 {
        show(&format!("OF_{index}"));
    }
    println!("{}", listed("SHARED").len());
}
