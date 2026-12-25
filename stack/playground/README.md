# The Try it page

A page with a few small Rattle programs, their contracts, and what the compiler, the proof checker `antt` and the program said. It is static: `index.html`, `page.js`, `style.css` and `recorded.json`. It has no server, keeps nothing on the visitor's computer, and asks for no file but its own.

**All results are recorded.** The page runs no compiler and no proof checker. A visitor can change a program and share the text through a link, but the page then shows no result, and says why.

`antt` does not build for the browser today. Its memory code calls the operating system, and both of its kernels ask for unwinding panics, which Rust's ready-made WebAssembly library does not have. So the page cannot check a proof.

## Look at it

```bash
python3 -m http.server --directory stack/playground --bind 127.0.0.1 8000   # then open http://127.0.0.1:8000
python3 -B stack/playground/test.py                                         # its test, in headless Chrome
```

## Change or add a program

Each program is a folder in `examples/`, and `examples.json` lists them with the result that each one has to have. After a change, record again on x86-64 Linux, with Bazel and the compiler at `rattle/build/rattle`:

```bash
python3 -B stack/playground/record.py
```

A recording that is not of the present sources fails `test_playground.py` in the repository's checks. The `crypto-proofs` workflow builds, proves and runs the programs again, and fails when they say something else than `recorded.json`. It then prints the new recording, so a computer without the compiler can take it from there.
