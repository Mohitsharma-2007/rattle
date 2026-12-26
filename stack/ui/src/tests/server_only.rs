use crate::{on_server, server_only};

server_only! {
    const WORD: &str = "server";

    fn word() -> &'static str {
        WORD
    }
}

#[test]
fn a_crates_own_tests_see_its_server_code() {
    assert_eq!(on_server!(word().len()), Some(6));
}

// A build with Rattle leaves out what follows: its std has no `std::process::Command`, and there is no rustc to run.
// `panic` is "abort" there and "unwind" under rustc, so the attribute keeps it under rustc only (stack/rattle.sh).
/// Builds `src/tests/server_only_app.rs` with `flags`, beside this test
/// program's libraries.
#[cfg(panic = "unwind")]
fn build(name: &str, flags: &[&str]) -> std::path::PathBuf {
    let libraries = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let source = std::path::Path::new(file!()).parent().unwrap().join("server_only_app.rs");
    let output = std::env::temp_dir().join(format!("ui-server-only-{}-{name}", std::process::id()));
    let status = std::process::Command::new("rustc")
        .args(["--edition", "2024", "--crate-name", "shop", "-L"])
        .arg(&libraries)
        .arg("--extern")
        .arg(format!("ui={}", libraries.join("libui.rlib").display()))
        .args(flags)
        .arg(&source)
        .arg("-o")
        .arg(&output)
        .status()
        .expect("rustc runs");
    assert!(status.success(), "the {name} build failed");
    output
}

#[test]
#[cfg(panic = "unwind")]
fn a_client_build_holds_no_marked_code() {
    // An object file, since a linker could drop what nothing calls.
    let object = ["--crate-type", "lib", "--emit", "obj"];
    let [client, server] = [("client.o", &object[..]), ("server.o", &[&object[..], &["--cfg", "rpc_server"]].concat())].map(|(name, flags)| {
        let output = build(name, flags);
        let bytes = std::fs::read(&output).unwrap();
        std::fs::remove_file(&output).unwrap();
        bytes
    });
    let holds = |bytes: &[u8], text: &str| bytes.windows(text.len()).any(|at| at == text.as_bytes());
    assert!(holds(&client, "shared-label") && holds(&client, "first_price"), "the client build lost the shared code");
    for text in ["server-only-item-52d8c3", "server-only-log-81fe06", "price_with_margin"] {
        assert!(holds(&server, text), "the server build lost {text}, so this test proves nothing");
        assert!(!holds(&client, text), "the client build holds {text}");
    }
}

#[test]
#[cfg(panic = "unwind")]
fn shared_code_gets_the_value_on_the_server_and_none_on_a_client() {
    for (name, flags, printed) in [("client", &[][..], "None"), ("server", &["--cfg", "rpc_server"][..], "Some(250)")] {
        let program = build(name, flags);
        let output = std::process::Command::new(&program).output().unwrap();
        std::fs::remove_file(&program).unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("shared-label {printed}\n"), "{name}");
    }
}
