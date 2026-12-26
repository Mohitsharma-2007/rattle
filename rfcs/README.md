# Open Rattle RFCs

Big changes start as an RFC (request for comments): a short design document that people discuss before anyone writes the code. The idea comes from [Rust's RFC process](https://github.com/rust-lang/rfcs), scaled down for a young project.

## When you need one

| Change | RFC? |
|---|---|
| A new target, OS model or processor model | Yes |
| A new language feature, or a change to what a contract means | Yes |
| A change to the trusted base that changes what is trusted | Yes |
| GPU, accelerator or Python/PyTorch design (#22, #24, #26) | Yes: each starts with a design note |
| Bug fixes, proofs, tests, docs, refactors | No: open a PR |
| Not sure | Ask on the issue |

## How it works

1. Comment on the tracking issue that you are writing one, so effort isn't split.
2. Copy `0000-template.md` to `0000-short-name.md`, fill it in, and open a PR that adds only that file.
3. Discussion happens on the PR. Change the text as the discussion settles things; keep a list of what changed under "Revisions" at the end.
4. A maintainer decides: **accepted** (the file is renamed to the PR number, e.g. `0031-ptx-backend.md`, gets a row in the index below, and the PR merges), **postponed**, or **declined** (closed, with the reasons). Accepted means "we want this, roughly this way", not "it must be done exactly so".
5. Implementation then lands as ordinary PRs that link the RFC. If the work shows the RFC was wrong, amend it with a follow-up PR.

An RFC may be written by a person, an agent, or both. The rules in [CONTRIBUTING.yaml](../CONTRIBUTING.yaml) on disclosure and licensing apply as to any PR.

## Index

| RFC | Title | Status |
|---|---|---|
| [0058](0058-front-end.md) | A front end and UI library | Accepted |
| [0074](0074-gpu-compute.md) | GPU compute from Rattle | Accepted |
| [0075](0075-python-interop.md) | Python and PyTorch interop | Accepted |
| [0076](0076-wasm-target.md) | A WebAssembly target | Accepted |
| [0149](0149-ml-accelerators.md) | ML accelerators through StableHLO | Accepted |
| [0157](0157-packages.md) | `cargo rattle`, a package manager whose packages are data | Accepted |
| [0184](0184-diagnostic-index.md) | An index of Rattle and AnTT diagnostics | Accepted |
| [0186](0186-antt-agent-tools.md) | AnTT proof goals for editors and agents | Accepted |
| [0190](0190-windows-target.md) | A Windows x86-64 target | Accepted |
| [0200](0200-macos-target.md) | macOS on Apple silicon | Accepted |
| [0398](0398-https.md) | HTTPS for the stack's server | Accepted |
| [0554](0554-package-index.md) | A package index and its website | Accepted |
| [0787](0787-llvm-backend.md) | An unproved LLVM backend | Accepted |
| [0993](0993-ptx-backend.md) | A MIR-to-PTX backend for NVIDIA GPUs | Accepted |
| [1239](1239-source-validation.md) | Check that the MIR means what the source says | Accepted |
| [1245](1245-environment-changes.md) | `set_var` and `remove_var` | Accepted |
| [1309](1309-overflow-diagnostic.md) | A shared overflow diagnostic | Accepted |
| [1542](1542-orm.md) | An ORM for the stack | Accepted |
