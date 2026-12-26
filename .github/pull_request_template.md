## What this changes

<!-- One or two sentences. Link the issue if there is one. -->

## How it was checked

<!-- Commands you ran and their result. -->

## What I could not check

<!-- Write what you did not build, test or reproduce, and why. If you checked everything, write that. -->

## Soundness

<!-- Only if this touches the trusted base (the paths in .github/CODEOWNERS).
     Say why the change cannot let a false statement through. CI fails
     without this section when a trusted path changes. Delete it otherwise. -->

## Checklist

- [ ] My checks are green: `tools/check.py` passed at `COMMIT` <!-- Required. Run `python3 tools/check.py` on your last commit and replace this line with the one it prints. If anything is red, fix it first: without a green line CI does not start and the PR cannot merge. -->
- [ ] I can explain every line of this PR.
- [ ] I may send this under Apache 2.0 (see CONTRIBUTING.yaml, inbound = outbound).
- [ ] Tests or proofs cover the change.
- [ ] This touches the trusted base (see CONTRIBUTING.yaml). If so, I explained why the change is sound.

## LLM use

- [ ] No LLM was used.
- [ ] An LLM helped. Model(s): <!-- TOOL SURFACE on OS / MACHINE (exact model), e.g. Claude Code CLI on macOS / Mac Studio M5 Ultra (claude-opus-5-5); surface: CLI, desktop app, web app, IDE extension, cloud agent or API; web app or cloud agent: "/ cloud"; machine model only, never memory or other specs; never a bare tool name --> and what it did: <!-- code / proofs / tests / docs --> Each commit carries an `Assisted-by:` trailer with the same text.
- [ ] Agent: HARNESS (MODEL) declares that the checks passed on what it submits. <!-- Required when an LLM helped. The agent that sends this writes its own name, in the same form as under Model(s), and ticks it, only after `tools/check.py` passed. If a check failed: help your owner get it green first, then submit. -->
