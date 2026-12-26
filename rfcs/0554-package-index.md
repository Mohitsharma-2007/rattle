- Start date: 2026-12-20
- RFC PR: #554
- Tracking issue: [#405](https://github.com/openrattleorg/rattle/issues/405)

# Summary

Give `cargo rattle` ([rfcs/0157-packages.md](0157-packages.md)) a place to find packages: an **index**, which is a Git repository with one append-only JSON Lines file per package, read over plain HTTPS. `cargo rattle publish` opens a pull request on it, and a bot that never runs code from the package merges it when a validator passes. A version never changes and can only be yanked. A static **website** built from the index has search, versions and a page per package. The index and the bot live in one GitHub repository, the website is built from it by Cloudflare Pages, and no copies of archives are kept for now.

The index is used when you write `Rattle.json`, never when you build. A build still reads only that file and checks the archive's SHA-256. A mark on the website is a statement by whoever runs the site, not a proof on your machine: only your own build proves anything.

# Motivation

[`rfcs/0157-packages.md`](0157-packages.md#finding-packages) leaves "find the URL yourself" as the first step and names an index as the fifth. Since then [`rattle/bazel/crates.bzl`](../rattle/bazel/crates.bzl) has learned to take a package from a `url` and its `sha256`, and [`stack/cargo-rattle`](../stack/cargo-rattle/README.md) (#513 and #520, by Zdgsd) has `cargo rattle pack`, `add URL` and `proof-status`. Its README says: "`cargo rattle add` takes a URL because there is no index yet (that is issue #405's job)."

Missing is the answer to "where is `http`, and which versions exist?" Issue #405 asked the maintainers three questions (where the index lives, which address the website has, whether to keep copies). They answered on 2026-12-20, and "Unresolved questions" has their words. Zdgsd asked on #405 whether an entry carries one release or the version list. This RFC says the version list, each with its URL and hash.

# Guide-level explanation

## Terms

This RFC uses these words only for these things.

| Term | Meaning |
|---|---|
| **Index** | The Git repository, as clients read it |
| **Package file** | The file of the index for one package |
| **Record** | One line of a package file: `owners`, `version`, `yank` or `unyank` |
| **Owner** | A GitHub account, by numeric id, that may add records |
| **Archive** | The `.zip` of one version, as in the RFC for packages |
| **Copy** | The project's own copy of an archive, found by its SHA-256. There are none for now (section 3) |
| **Lock** | The `packages` part of a program's `Rattle.json`. The only thing a build reads |
| **Validator** | The program that decides whether a pull request on the index is valid |
| **Bot** | The scheduled workflow that runs the validator and merges |
| **Declared** | What a package's manifest and `specs/` say, read without a build |
| **Report** | The result of a build of a package on a machine of the project |
| **Checked** | The website level that shows a report |

## Which commands exist

`stack/cargo-rattle/cargo-rattle` is v0.1.0, in Python.

| Command | Today | With this RFC |
|---|---|---|
| `cargo rattle pack [FOLDER]` | Exists. Makes `NAME-VERSION.zip`, prints its sha256 | Unchanged |
| `cargo rattle add URL` | Exists. Downloads, checks the hash, writes `{version, url, sha256}` | Unchanged. An argument that does not start with `https://` or `file:///` is a name |
| `cargo rattle add NAME`, `update`, `audit` | New | Look up a name; take newer versions; compare the lock with the index |
| `cargo rattle publish URL`, `yank`, `unyank`, `owners` | New | Add one record by pull request |
| `cargo rattle proof-status` | Exists. Prints a "proved" mark from `rattle.toml` | Unchanged (see section 5) |

`cargo rattle review` (step 4 of the RFC for packages) exists nowhere yet.

## Using

`cargo rattle add http` picks the newest version of `http` that is not yanked and writes the line you would have typed:

```json
{
  "packages": {
    "http": {
      "version": "0.1.1",
      "url": "https://github.com/someone/http/releases/download/v0.1.1/http-0.1.1.zip",
      "sha256": "b2bc88467c1dc2631530efd32d636ecca9c60eb32e458be6627638e58e6e7d86"
    }
  }
}
```

While there are no copies (section 3), `mirrors` stays empty and `add` writes none. If `http` has `requires`, `add` also adds those packages, at the least version that meets every `requires`. `cargo rattle audit` lists yanked versions with their reason, and any version whose hash in the index differs from your lock. That must never happen.

## Publishing

Run `cargo rattle pack`, upload the archive as a release asset of your repository (not GitHub's generated archive for a tag, see [the RFC for packages](0157-packages.md#prior-art)), then:

```
cargo rattle publish https://github.com/someone/http/releases/download/v0.1.1/http-0.1.1.zip
```

It downloads the archive, builds the record from the archive's `Rattle.json`, forks the index, adds one line to `packages/ht/http.json` and opens a pull request. The bot validates and merges it, usually within ten minutes, or comments why not. The first version of a name makes you its owner.

`cargo rattle yank http 0.1.0 "unsound contract of Request::parse"` appends a yank record. Locks that name that version go on building, as with Go's [`retract`](https://go.dev/ref/mod#go-mod-file-retract) ("Builds that depend on retracted versions should continue to work"), but `add` and `update` skip it.

# Reference-level explanation

## 1. The index

### Layout and names

```
package-index/
  config.json      {"schema": 1}
  reserved.txt
  hosts.txt
  packages/ht/http.json
  packages/as/ascii.json
```

A client takes the index's URL from its settings. A key `archives`, the URL of a copy by hash, is added to `config.json` the day copies exist; until then a client knows of none.

**Names.** `crates.bzl` fails a name unless it "needs a name of lowercase letters and digits that starts with a letter", and fails one that "has the name of a crate in Rattle's library". `stack/cargo-rattle` has the same rule (`^[a-z][a-z0-9]*$`). The index adds a length of 3 to 32, in the index only: `crates.bzl` stays as it is. `reserved.txt` holds `rattle`, `cargo` and `antt` (Rust's `cargo` crate belongs to Rust in the same way), and the crates of Rattle's library.

**Paths.** A package's file is `packages/` + the first two letters + `/` + the name + `.json`. GitHub [recommends at most 3,000 entries in a directory](https://docs.github.com/en/repositories/creating-and-managing-repositories/repository-limits). Two letters keep that for about 2.8 million packages (26 x 36 folders x 3,000).

**Hosts.** `hosts.txt` is one lowercase host name per line, no blank line: the only hosts that a download may ask, for the `url` of a record and for each redirect on the way. A maintainer changes it by pull request, as `reserved.txt`. Taking a host off the list stops new versions there. The records that name it stay valid, since a record never changes. It starts with `github.com` and `release-assets.githubusercontent.com` (on 2026-12-20 GitHub answered a request for a release asset with a redirect to that host). For a list: opening a pull request can't make GitHub's runners ask any server in the world, so there is nothing to scan from and nothing to flood, and the checks on addresses (V4) are no longer the only wall. Against: authors on other hosts (GitLab, Codeberg, their own domain) can't publish until a maintainer adds the host, a listed host can still serve anything (any GitHub account can host a file), and GitHub moves its redirect hosts now and then, which fails closed with a reason until the list follows. The default is the list; question 8 asks.

### Package file

JSON Lines: one object per line, UTF-8, `\n`, no blank line. The file after a change must begin with the exact bytes of the file before. crates.io differs: "The JSON objects should not be modified after they are added except for the `yanked` field" ([docs](https://doc.rust-lang.org/cargo/reference/registry-index.html)). Here a yank is a new line, so nothing is edited.

| `t` | Other keys, in this order | Meaning |
|---|---|---|
| `owners` | `github`: list of `{"id": number, "login": text}` | Who may add records from now on; the latest counts. First line of every file. `login` is display only, see below |
| `version` | `vers`, `url`, `sha256`, `size`, `crates`, `requires`, `rattle`, `description`, `license`, `repository` | One published version |
| `yank` | `vers`, `reason` | Do not choose this version |
| `unyank` | `vers` | Undo the latest `yank` of it |

For `version`:

- `vers` is three numbers without leading zeros, as `_check_version` requires ("needs a version of three numbers, like \"0.1.0\"").
- `url` is `https://`, a lowercase host name, and a path of letters, digits, `-._~` and `/`, with `%` and two upper case hex digits for any other byte (the extension also takes `file:///`; the index does not). It has no port (the port is 443), user name, query or fragment, no empty, `.` or `..` part, and at most 1,024 characters. An escape may not stand for a letter, a digit, one of `-._~`, `/`, `\` or a control. So a URL has one spelling, and no part of it changes where a runner connects or what it sends. Its host is in `hosts.txt`. `repository` has the same form, but its host is never asked and needs no entry. `sha256` is 64 lowercase hex digits.
- `size` is the archive's bytes, at most 32 MiB: `_MOST_BYTES = 32 << 20` in `crates.bzl` ("The largest archive, in bytes. A package is source code."), and `MOST_BYTES` in `stack/cargo-rattle`.
- `crates` is the sorted crate names of the manifest. `requires` is the manifest's `requires`. `crates.bzl` refuses that key today (`_LATER = ["requires"]`), so it is `{}` until step 3 of the RFC for packages. `rattle` is the manifest's commit hint, left out if absent.
- Every name in `requires` has a package file in the index at `main`, with a `version` record for exactly the version asked for that is not yanked then; at most 32 names. A name that nobody owns yet could be taken later by anyone, and `add` would then pull that package into every user of this one. A version can only ask for what was merged before it, so no cycle can exist. A later yank of a required version breaks nothing: locks keep building, and `add` skips it, as for any yank.
- `description` and `reason` have no control character, no character that changes direction (U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to U+2069), no zero-width or filler character, no variation selector and no space but U+0020, and do not begin or end with a space: such characters make a line read other than it is written. Every other field that the website or the bot shows is ASCII.
- `login` is for display. It is the login that GitHub gives the account when the record merges: the bot reads it from the pull request for the author and from the approving review for an added owner, and the validator refuses an `owners` record with another (case ignored). Nothing is decided by it: V3 reads ids, since a login can be renamed and then claimed by someone else. The website shows it as plain text beside the id and links nothing from it.
- `description` (at most 280 characters, optional), `license` (an [SPDX](https://spdx.org/licenses/) expression, required) and `repository` (an `https://` URL, optional) are **written by the author into the record**, since the extension rejects unknown manifest keys and a new key would change a trusted file for no gain. `publish` takes them from flags or `rattle.toml`. The validator checks their form, not their truth.

The rest comes from the archive's manifest. The validator builds the record from it and requires the line to be byte for byte the same: compact JSON, keys in the table's order (`json.dumps(record, separators=(",", ":"), ensure_ascii=False)`). So the index holds no claim about name, version, crates or requirements that the archive does not make.

A record is at most 4 KiB, a file at most 1 MiB. Readers ignore unknown keys and record types, so `schema` 1 can grow; the validator refuses them. The latest `yank` or `unyank` of a version decides whether it is yanked.

### Example

`packages/ht/http.json`. The hashes are those of the strings "http-0.1.0 example archive" and "http-0.1.1 example archive". User id 1000001 is invented. `requires` is shown as it will look after step 3 of the RFC for packages. `hosts.txt` has `github.com` and `release-assets.githubusercontent.com`.

```
{"t":"owners","github":[{"id":1000001,"login":"someone"}]}
{"t":"version","vers":"0.1.0","url":"https://github.com/someone/http/releases/download/v0.1.0/http-0.1.0.zip","sha256":"53d60abdb42fd37a50a40c2d55ec8ca1a9e049bb4301035c13eafb6fa31753bb","size":48211,"crates":["http"],"requires":{"ascii":"0.2.0"},"description":"An HTTP/1.1 parser","license":"Apache-2.0"}
{"t":"version","vers":"0.1.1","url":"https://github.com/someone/http/releases/download/v0.1.1/http-0.1.1.zip","sha256":"b2bc88467c1dc2631530efd32d636ecca9c60eb32e458be6627638e58e6e7d86","size":48390,"crates":["http"],"requires":{"ascii":"0.2.0"},"description":"An HTTP/1.1 parser","license":"Apache-2.0"}
{"t":"yank","vers":"0.1.0","reason":"unsound contract of Request::parse, fixed in 0.1.1"}
```

`packages/as/ascii.json`, which `requires` needs (the hash is that of "ascii-0.2.0 example archive"):

```
{"t":"owners","github":[{"id":1000001,"login":"someone"}]}
{"t":"version","vers":"0.2.0","url":"https://github.com/someone/ascii/releases/download/v0.2.0/ascii-0.2.0.zip","sha256":"7a1f4a36887973c1b60d45013062733e5ecc44c3695ed37e1a500fb7b6dede26","size":9120,"crates":["ascii"],"requires":{},"description":"ASCII text helpers","license":"Apache-2.0"}
```

`add http` drops 0.1.0, chooses 0.1.1, fetches `packages/as/ascii.json` for `requires`, and takes the least version that meets every requirement ([minimal version selection](0157-packages.md#versions)), with no archive and no solver.

### Reading it

A client asks only for the files it needs, sends `If-None-Match` with the ETag it kept, and gets `304` when nothing changed. This is crates.io's [sparse protocol](https://doc.rust-lang.org/cargo/reference/registry-index.html) ("Cargo caches the crate metadata files, and captures the ETag or Last-Modified HTTP header from the server for each entry"), adopted because with a Git index "clients must download the entire index" ([Rust blog](https://blog.rust-lang.org/2022/06/22/sparse-registry-testing/)). No client here clones. A record is about 300 bytes (the two version lines above are 304), so 500 versions are about 150 KB.

Two sources are tried in order, from the client's settings:

1. `https://crates.openrattle.org/index/`, on Cloudflare Pages, which ["always sends Etag headers for 200 OK responses"](https://developers.cloudflare.com/pages/configuration/serving-pages/) and answers `304` on a match.
2. `https://raw.githubusercontent.com/openrattleorg/crates-index/main/`, which needs no service of ours. On 2026-12-20 a raw file of this repository came back with `Cache-Control: max-age=300` and an `ETag`. I found no documented rate limit, so this is the fallback.

Until the Cloudflare project is connected, GitHub Pages serves `main` as it is at `https://crates.openrattle.org/`, with the files at its root and not under `/index/`. No client should use that address. On 2026-12-20 it sent an `ETag` and `Cache-Control: max-age=600` and answered `If-None-Match` with `304`; GitHub's documentation says nothing about either.

The history is never squashed, unlike crates.io's (["to minimize the history Cargo needs to download"](https://blog.rust-lang.org/2022/02/14/crates-io-snapshot-branches/)), which matters only to clients that clone. A history nobody rewrites is part of what the index promises.

### How it joins what exists

A program's `Rattle.json` entry takes one more key, `mirrors` (step 5, which waits until copies exist), since `crates.bzl` refuses unknown keys. Its `rctx.download` then gets `[url] + mirrors`. Bazel's [`download`](https://bazel.build/rules/lib/builtins/repository_ctx#download) takes a "List of mirror URLs referencing the same file", and with a `sha256` "the repository cache will first be checked for a file with the given hash". A mirror is untrusted: the hash decides.

The extension never reads the index. A deleted or hijacked index can stop `add` and `update`. It can't change a build.

## 2. Publishing

### The bot

The bot follows [`automerge.yml`](../.github/workflows/automerge.yml) and not `pull_request_target`. GitHub's [docs](https://docs.github.com/en/actions/reference/security/securely-using-pull_request_target) say it provides "a default event policy that blocks the `pull_request_target` event in public repositories", and this repository's `test_automerge_gate.py` fails if any workflow names that event.

- It runs on `schedule` and `workflow_dispatch`. ["Scheduled workflows run on the latest commit on the default branch. The shortest interval you can run scheduled workflows is once every 5 minutes"](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#schedule). The same page says runs "can be delayed during periods of high loads" and, in a public repository, are "automatically disabled when no repository activity has occurred in 60 days". So the merge comes usually within ten minutes, and a quiet index needs a keep-alive.
- A scheduled run is not triggered by a pull request, so the setting that holds a first-time contributor's workflow for approval ([settings page](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-github-actions-settings-for-a-repository), about "workflows on pull requests") should not apply. That is my reading; step 4 tries it.
- A merge by `GITHUB_TOKEN` starts no `push` workflow ("events triggered by the `GITHUB_TOKEN` will not create a new workflow run", except `workflow_dispatch` and `repository_dispatch`: [docs](https://docs.github.com/en/actions/concepts/security/github_token)). The site is not built by a workflow but by Cloudflare, which builds on a push to the repository; whether a merge made with `GITHUB_TOKEN` starts that build, I did not verify.

One run at a time (`concurrency`, no cancelling):

1. For each open pull request, a few per run: read `head.sha`, the author's numeric `user.id` and the changed files from the REST API; `git fetch` the head and verify it is `head.sha`; read files with `git show SHA:PATH`. **Never check out the head.** A review counts only for that exact head: its `commit_id` is `head.sha`, it is the account's latest review of that commit, and it says approved. A push, a later change request or a dismissal ends it, since an approval of an earlier commit approved other bytes. The label `hold` makes the bot skip a pull request; only maintainers can set it (nobody else has the triage role in the repository's settings), and the run lists each skipped pull request in its log, so none can be hidden.
2. **Job `validate`** (`contents: read` and `pull-requests: read`, no secrets) runs the validator, from a pinned commit of this repository, on the index at `main` and the pull request's change (the pull request merged into `main` in memory with `git merge-tree`, so a branch that fell behind does not look like a change of other files), and the archive. V4 to V6 run only for a pull request whose V1 to V3 passed for that head commit, and an account causes at most ten downloads in 24 hours (the bot counts them from its own comments, which name the archive's hash of each): else opening a pull request would be enough to make GitHub's runner fetch. It outputs a number, a SHA, the archive's SHA-256 and a verdict. In the read-only first version a third job, with only the right to comment, checks the shape of those outputs and writes the comment; in step 6 jobs `recheck` and `merge` take that place.
3. **Job `recheck`** (`contents: read`, no secrets, a runner of its own) downloads the archive again from the record's URL and runs V4 to V6 on those bytes. It reads nothing from `validate`. The zip reader is the largest piece of code that reads a stranger's bytes, and a job can't vouch for itself: if a flaw in it made `validate` say "valid", `recheck` would have to fail the same way on bytes that came to another runner. The merge job holds the write token and never parses an archive.
4. **Job `merge`** (the write token is here only) runs default-branch code and takes a number, a SHA and an archive hash from jobs 1 and 3, and goes on only if both name the same three and both say ok. It repeats V1 to V3 (text only, with the host and `requires` rules), then runs `gh pr merge N --merge --match-head-commit SHA`: "Commit SHA that the pull request head must match to allow merge" ([gh manual](https://cli.github.com/manual/gh_pr_merge)). The REST `sha` answers `409` "if sha was provided and pull request head did not match" ([REST docs](https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request)). A push after validation changes the SHA, and nothing merges.
5. One merge per run, validated against the `main` of that moment.

The bot never runs, builds, imports or installs anything from a package or pull request, other than V7's `bazel query`.

### What the validator does

| # | Rule |
|---|---|
| V1 | **The change.** Exactly one file under `packages/` changed, at the path its name gives, and nothing else (so no workflow, no `config.json`). The old bytes are a prefix of the new. The added lines are one of: `owners` + `version` (new name); one `version`; one `yank` or `unyank`; one `owners`. Each line is JSON without duplicate keys, with exactly the keys above |
| V2 | **The name**, if new. 3 to 32 characters; not in `reserved.txt`. Its *confusable key* (`0` read as `o`, `1` as `l`, `rn` as `m`) differs from every other name's. A name within edit distance one of another waits for a maintainer (`needs-human`). At most three new names per account in 24 hours, counting the account's open pull requests that have a lower number than this one (else many opened together would each be judged against the merged ones only; the oldest goes first). These rules are this RFC's own, not taken from a registry |
| V3 | **The owner.** The author's numeric `user.id` is in the latest `owners` record of the base file; for a new name, the first `owners` record names the author alone. Ids, not logins: after a rename "your old username becomes available for anyone else to claim" ([docs](https://docs.github.com/en/account-and-profile/concepts/username-changes)). The `login` of an added owner is the one GitHub gave that account (section 1). Every `requires` of an added `version` exists at `main` and is not yanked (section 1) |
| V4 | **The download**, for a pull request that passed V1 to V3, by the rules below. `url` is on a host of `hosts.txt`. The bytes have the record's length and SHA-256 |
| V5 | **The zip**, parsed in memory, never extracted by the validator. At most 10,000 entries and 256 MiB uncompressed. Every name starts with `NAME-VERS/`, has no `..`, no leading `/`, no backslash, no duplicate (also after case folding), no symbolic link, and keeps to the rules on names below. Local headers agree with the central directory. (`crates.bzl` notes that "both readers write outside of it for a name with `..`".) |
| V6 | **The manifest.** `NAME-VERS/Rattle.json`, parsed with depth and size limits and duplicate keys refused (a parser that keeps the last and one that keeps the first would see different files). The record equals the one made from it, in the fields named below |
| V7 | **The package's own rules, by the real extension.** A program whose `Rattle.json` names the archive by a `file:///` URL and the hash, and `bazel query @NAME//...` at the pinned commit. This is what [`check.sh`](../rattle/tests/packages/check.sh) does ("It analyzes rules and runs none of them, so it needs no built compiler"). So a package is in the index if and only if the extension accepts it. Bazel unpacks the zip here, in the job without secrets, as every build does. I have not run this on a real archive |

**V4, the download.** Each rule has its reason after it.

1. *Who may cause one.* Nothing is fetched before V1 to V3 pass for the head commit, and an account causes at most ten downloads in 24 hours. Else opening a pull request would be enough to make GitHub's runner fetch.
2. *Where.* `https`, port 443, and a host of `hosts.txt`, for the URL of the record and for every redirect. At most three redirects (301, 302, 303, 307 or 308), each `https` with the same rules on the host and port; a redirect may have a query (GitHub's own has one), and a relative `Location` is made absolute first. Else any public server on any port could be asked, and the reason that comes back tells which ones answer.
3. *Which addresses.* The name is looked up, and every address that comes back has to be globally reachable according to the IANA special-purpose registries, which is what `is_global` of Python's `ipaddress` answers, and not `168.63.129.16` (Azure's host service, which looks public, and the runners are on Azure). An IPv6 address that carries an IPv4 one (mapped, NAT64, 6to4, Teredo) is refused. It is an allow rule, so an address that the rule has never heard of is refused, where a list of bad ranges lets the next special range through. A test fixes the answer for a table of addresses on both Pythons, since `is_global` changed between releases.
4. *The address that was checked is the one connected to,* for the first request and for each redirect. The connection goes to the address itself, and TLS names the host and checks the certificate against it with the system's roots (TLS 1.2 or later). A second lookup is a second answer.
5. *One time limit* of 60 seconds from the first lookup to the last byte, lookups included. `getaddrinfo` can't be interrupted from Python, so the lookup runs where it can be given up on, and the job's own `timeout-minutes` ends what the limit does not.
6. *A size limit.* No more is read than the record's `size` and one byte more, to see that there is more, and never more than 32 MiB. The request asks for no content coding (`identity`), and a response with one is refused.
7. *Nothing else leaves.* A `GET` with a fixed `User-Agent`, no cookie, no credentials, no proxy from the environment. What the server sent is never quoted in a reason.
8. *A download that fails* (no answer, no connection, the time limit) is a refusal for that head commit and not a retry: the author pushes again, which counts against the ten. A retry loop would ask the same server again and again, and the cap would mean nothing.

**V5, names.** An archive is unpacked on every user's machine, so a name has to mean one thing on all of them. Each part of a name is at most 64 bytes, the whole name at most 200 (a Windows path is 260, and the archive is unpacked below a long folder), and there are at most 16 folders below `NAME-VERS/`. No part is a device name of Windows (`con`, `prn`, `aux`, `nul`, `conin$`, `conout$`, `com0` to `com9`, `lpt0` to `lpt9`), in any case, with or without an extension, and with or without spaces before the dot (Windows ignores them); none has one of `<>:"|?*` (a colon makes a drive or a data stream) or begins with a space; none ends in a dot or a space. No part is named like a file for Bazel, in any case: `BUILD`, `BUILD.bazel`, `MODULE.bazel`, `REPO.bazel`, `WORKSPACE`, `WORKSPACE.bazel`, or a name that ends in `.bzl`. `crates.bzl` refuses these in a crate's folders and ignores them elsewhere; the index refuses them everywhere, so that an archive reads the same in every tool, and V7 has nothing to find there. The archive of `rattle/tests/packages` passes.

**V6, what must be equal.** The record equals what the builder makes from the manifest in `crates` (the manifest's sorted names), `requires` and `rattle`; the manifest's `name` and `version` are the package's own. `url`, `sha256` and `size` are what V4 saw. `license`, `description` and `repository` are the author's words and are in no manifest. What the manifest says about a crate (`axioms`, `unproved`, `deps`) is not in the record: the website reads it from the archive, as "declared".

**Owner changes.** An `owners` record must be added by a current owner. It may add accounts only if each added account approves the pull request. It may remove only the author. Removing anyone else, or leaving no owner, waits for a maintainer, who may also take back an abandoned or squatted name. Model: [RFC 3463](https://rust-lang.github.io/rfcs/3463-crates-io-policy-update.html) ("If the current owner agrees, they can add you as an owner").

The validator is `.github/scripts/crate_index.py` with its test and vectors beside it (see question 6 for why there). The index repository's workflow checks this repository out at a pinned commit (`RATTLE_COMMIT`), which a maintainer moves by pull request, and as its first step stops unless that commit is on `main` of this repository: `git fetch origin main` and `git merge-base --is-ancestor "$RATTLE_COMMIT" origin/main`. (A fetch by SHA also finds a commit that exists only in a fork's network.) `build.sh` has the same pin and the same check. The validator, `stack/cargo-rattle` and the website builder pass the same vectors.

## 3. Archive copies

**Decision (maintainer, #405, 2026-12-20): no copies for now.** In the maintainer's words: "no R2 and no other paid storage. Anything we host goes on GitHub (Pages, or release assets if it comes to that). Until then `mirrors` stays empty." So `config.json` has no `archives` key, `crates.bzl` needs no `mirrors` yet (step 5 waits), and the bot stores nothing.

**What it costs.** Without a copy, one deleted release breaks every build that locks it, and a hash can't bring a file back. crates.io [serves every crate file itself](https://github.com/rust-lang/crates.io/blob/main/docs/ARCHITECTURE.md): "Crate files are immutable once published". The lock still names the author's URL and the hash, so a build fails loudly and never changes, and anyone can re-host the file.

**If it comes to that.** Copies go on GitHub, as the maintainer said. A GitHub Pages site can hold only so many: "Published GitHub Pages sites may be no larger than 1 GB" and "GitHub Pages sites have a _soft_ bandwidth limit of 100 GB per month" ([limits](https://docs.github.com/en/pages/getting-started-with-github-pages/github-pages-limits)). Release assets of a separate repository ("There is no limit on the total size of a release, nor bandwidth usage", and "Each file included in a release must be under" the file limit: [docs](https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases)) have a URL that is not a function of the hash, so each copy's URL would go into the `mirrors` of the lock, or into a list that `config.json` names. That needs its own change to this RFC.

**Takedown, if copies exist.** A copy needs the author's permission, so `license` is required and the terms of use say that publishing grants the right to keep a copy. A maintainer can remove an object for a legal reason or malware; the record stays, with a `yank` that says why.

## 4. The website

A static site built by one script from the index, in a Cloudflare Pages project of its own at `crates.openrattle.org`, connected to the Git repository `openrattleorg/crates-index` and built by Cloudflare from it, with no key or token in GitHub (the maintainers' decision on #405, 2026-12-20, 12:28 UTC). It replaces the first answer of the same day, GitHub Pages, which stays on only until Cloudflare is connected. It is not part of `site/` (an owned path), so a publish never redeploys the main page.

**Static files only.** The project has no `functions/` folder and no `_worker.js`, which Pages would run as code on every request ([advanced mode](https://developers.cloudflare.com/pages/functions/advanced-mode/): "the entire `/functions` directory is ignored" once a `_worker.js` is there). A `build.sh` at the root of the index repository is the build command (`bash build.sh`) and `public` the output folder. It fetches `openrattleorg/rattle` at a commit it names by SHA, runs `lint` and the site builder, compares each index file with the output byte for byte, and refuses an output that holds `functions/`, `_worker.js`, `_routes.json` or `_redirects`, or a repository that does. What Cloudflare builds and serves on the real address is therefore the production branch (`main`) at one commit, whose files only a maintainer merges; V1 lets a pull request add one file under `packages/` and nothing else, and the site builder reads such a file as data. A change to `build.sh`, to its pinned commit or to the project's settings is a maintainer's.

**Previews.** Cloudflare's [GitHub integration](https://developers.cloudflare.com/pages/configuration/git-integration/github-integration/) says: "preview URLs will not be created for pull requests created from forks of your repository". A branch of the repository itself does get one ("By default, Pages will automatically deploy any and every commit to a preview branch"), and the maintainers have write access, so the preview branch control is set to **None** ([branch deployment controls](https://developers.cloudflare.com/pages/configuration/branch-build-controls/)). Previews never touch a custom domain ("Any custom domains, as well as your `user-example.pages.dev` site, will not be affected by preview deployments": [preview deployments](https://developers.cloudflare.com/pages/configuration/preview-deployments/)).

The index files are served below the site, at `/index/`, so that no file of the site can have the path of a file of the index and the address that a client reads does not change. The site is at the root of its own domain; on the GitHub Pages address of the interim it would be under `/crates-index/`, where a link that starts with `/` points elsewhere, so nothing but the index files is promised there.

Pages: `/` (search, newest), `/p/NAME/` (versions, yanks, owners, license, repository, dependents, readme, "what it declares"), `/search.json` (name, description and latest version of each package, searched in the browser), `/404.html` and `/index/…`. Cloudflare: "You can define a custom page to be displayed when Pages cannot find a requested file by creating a `404.html` file", and "A top-level `404.html` disables the fallback" to the root `index.html` ([serving Pages](https://developers.cloudflare.com/pages/configuration/serving-pages/)).

[Pages' limits](https://developers.cloudflare.com/pages/platform/limits/): "Cloudflare Pages sites can contain up to 20,000 files on the Free plan" and 100,000 on paid plans; "The maximum file size for a single Cloudflare Pages site asset is 25 MiB"; "Builds time out after 20 minutes"; 500 builds a month on Free, one at a time; "A `_headers` file can have a maximum of 100 header rules" of at most 2,000 characters a line. At two files a package the file limit is about 10,000 packages, and each merge is one build, so 500 merges a month on Free. The build runs in [Ubuntu 22.04 with Python 3.13.3 by default](https://developers.cloudflare.com/pages/configuration/build-image/) (build system version 3; `PYTHON_VERSION` or `.python-version` changes it); the page lists no git version. Readmes are rendered with no raw HTML, under the `Content-Security-Policy` that the builder writes into `_headers` ("a plain text file called `_headers` ... in the static asset directory of your project": [headers](https://developers.cloudflare.com/pages/configuration/headers/)). A Git-connected build counts against the 500 builds a month.

**The download on a package page.** The page links the author's `url` and shows the record's `sha256`, and says what that is: your client takes the bytes from that server and accepts them only with this SHA-256; the project did not host the file, and a server can send other bytes to others, which then do not install. All text of a record is escaped and never read as markup, and `repository` is the only link made from record text, with `rel="nofollow noopener"`.

### What the website shows, and what it means

| Level | What | Who is trusted |
|---|---|---|
| **Declared** | Per crate: `axioms`, `unproved`, `unproved_tests`, `deps`; the text of `specs/`. From the archive's manifest and files | The index, for what the archive contains. Nobody for what it means: a build takes these keys as inputs, and each crate has to list the axioms of its dependencies ([REFERENCE.md](../rattle/docs/REFERENCE.md)), but a weak contract is still weak |
| **Checked** | A report: the build of this version passed or failed at a Rattle commit; the axioms the verdict printed; the modules left unproved. Made after the merge; publishing never waits for it | The project's verifier machine and the trusted base |
| **Yours** | What your program's verdict says | Your build and the threat model's trusted base |

**A verdict shown on a website is not a proof on the reader's machine.** "Declared" says what the author wrote. "Checked" says that a machine of the project once said yes, to be believed as far as you believe the project and that machine. You hold neither. The page says so beside the mark, names who checked, at which commit and when, and gives the command for the same verdict on your own machine. Only a build you run, with your own AnTT, gives a verdict you can rely on, and the RFC for packages already makes every build do that.

"Checked" builds hostile source, which [the threat model](../rattle/docs/THREAT_MODEL.md) does not defend against ("We don't defend against hostile source code, dependencies or build files"). It needs a sandbox and a Rattle compiler in CI, which takes hours to build. It is out of scope and needs its own RFC (step 9).

## 5. What each step trusts

| Step | You rely on | What it can't do |
|---|---|---|
| `add NAME` | The index gave the hash of what the author published; the validator ran; the account owned the name | Show the author is honest or the contracts right. About the trust of copying a URL and hash from a web page, plus a validator |
| A build, `audit` | The lock, `crates.bzl`, Bazel's SHA-256 check, AnTT in your build. `audit` asks the index | A build never asks the index. A lying index can silence `audit`, not change a build |
| Website | Whoever runs it; for "checked", the verifier | Be a proof on your machine |
| `proof-status` | `rattle.toml`, the author's own file | It prints "proved" from a field the author wrote, though the RFC for packages gave manifests no `proved` key. The website does not show that mark |

**The index promises:** (1) for a name and version there is at most one record, and its `sha256` never changes; (2) a record was added by an account that owned the name then, and says what the archive's manifest says; (3) the archive the validator downloaded had that hash and passed the extension's rules; (4) nothing from a package ran while it was validated, other than V7's `bazel query`.

**A client takes the hash from the record and from nowhere else.** It accepts the bytes of a download only if their SHA-256 is the record's, whatever the server or a header says, and so a server that sends the validator one file and a user another can break a user's install and nothing more.

**It does not promise** that an author is honest, that contracts say what you want, that proofs hold, that an author's URL stays up, that an account wasn't taken over, that a name isn't a squat, or that two clients see the same file. Go's [checksum database](https://go.dev/blog/module-mirror-launch) detects the last.

## 6. Attacks

| Attack | What stops it, and what does not |
|---|---|
| **A pull request edits the workflow or validator** | The workflow that runs is the default branch's; the validator is from a pinned commit that must be on `main` here; V1 allows one file under `packages/`. *Not stopped:* a maintainer merging a bad change to the workflow or the pin |
| **A fork changes a package file it doesn't own** | V3 compares the author's numeric id with the base file's latest `owners`; V1 refuses any change to an old line |
| **Gap between the validated and the merged commit** | `--match-head-commit`; one merge per run against the current `main`. *Not stopped:* a maintainer merging in between. Two edits of one file then conflict, but two confusable new names in different files could both pass |
| **The URL serves other bytes to the validator than to users** | The record holds the validator's hash, a client accepts only bytes with it, and `recheck` downloads once more from another runner. It can break a build, not change one (with copies, `mirrors` would have the validated ones). *Not stopped:* a server that tells apart who asks |
| **A pull request that makes GitHub's runner ask servers of its choice** | Nothing is fetched before V1 to V3 pass, at most ten downloads per account in 24 hours, and only hosts of `hosts.txt` on port 443 for each hop. *Not stopped:* a listed host that serves what it likes |
| **A redirect to a private address; a zip bomb, `..` path or duplicate name** | V4 to V6: public addresses only, the address that was checked is the one used. The extension also keeps only entries below one folder. *Not stopped:* a hole in the runner's own network policy |
| **A name that Windows or Bazel reads as something else** (`nul`, `a:b`, `BUILD.bazel`) | V5's rules on names |
| **A requirement on a name that nobody has, taken later by an attacker** | `requires` must exist at `main` and not be yanked when the record merges |
| **A login that names someone else** | V3 holds `login` to what GitHub gave the bot; the website links nothing from it |
| **An approval given for other bytes** | A review counts for the exact head commit only |
| **Squatting, confusable names** | V2, the daily limit (open pull requests count), `needs-human`. *Not stopped:* a squatter with many accounts, or pairs V2's key doesn't map |
| **An `owners` record that removes the other owners** | Only the author can be removed; the rest needs a maintainer; a package can't be left without owner |
| **A compromised owner account** | *Nothing stops it from publishing a new version or adding an attacker as owner* (the attacker approves their own addition). Old versions don't change, no lock moves until its owner runs `update`, and owners and maintainers can yank. A delay before `update` takes a new version would help (question 7) |
| **A bug in the zip parser or Bazel's extractor during validation** | The job has no secrets. It could forge "valid" to job `merge`, which repeats V1 to V3 only. *Not stopped:* a listed package the extension would refuse; every build runs the extension again |
| **Index history rewritten** | No force push or deletion on `main`; a rewrite shows to anyone with an older clone and to `audit`. *Not stopped:* the operator showing one person other files, or a compromise of the GitHub organization |

## 7. Steps

Each step is one pull request (or a few), has its own tests, and is useful alone.

1. **The format and the validator for index changes:** `.github/scripts/crate_index.py` with V1 to V3 and the record builder (no network, no archive, no Bazel), its test, and vectors (the example above as a valid index, one invalid case per refusal). *Done when:* the vectors pass in CI and the example's lines are rebuilt byte for byte from a manifest. Anyone can then run an index on a static host.
2. **`cargo rattle add NAME`, `update`, `audit`** in `stack/cargo-rattle`, against an index folder or URL, passing the same vectors. *Done when:* `add http` on the example index writes the lock above and `audit` reports the yank.
3. **The archive part:** V4 to V6, with built hostile zips (duplicate name, `../x`, symbolic link, bomb, header mismatch, duplicate JSON key, a name that Windows or Bazel reads otherwise, one that is too deep or too long) and a download that is tried against a redirect to a private address, to a host that is not listed, to another port, and to an address from the table of V4. *Done when:* each is refused with its reason and the archive of `tests/packages` passes.
4. **The index repository and a read-only bot:** `config.json`, `reserved.txt`, `hosts.txt`, branch protection, and a workflow that validates every pull request and comments, while maintainers merge by hand; with a trial pull request from an account that has never contributed. The bot runs V1 to V3; V4 to V7 (the download, which V7 needs for its archive) are done by hand until step 3 and the download land. *Done when:* a good pull request passes, and one that edits a workflow or changes a past line gets its reason. A wrong hash gets its reason only from V4.
5. **`mirrors` in `crates.bzl`** (trusted path), with cases in `check.sh`: a dead first mirror, a mirror with other bytes, an `http://` mirror, a non-string value. *Waits until copies exist* (section 3): with no copies, nothing writes a `mirrors` list. *Done when:* a lock with a dead `url` and a good mirror builds, and other bytes fail with the hash error.
6. **Jobs `recheck` and `merge`:** `--match-head-commit`. *Done when:* a good pull request merges alone, a push after validation does not merge, and a pull request for which `recheck` says another hash does not merge. Copies are not part of it for now.
7. **`cargo rattle publish`, `yank`, `unyank`, `owners`.** *Done when:* a package goes from a folder to a merged record with no hand edit.
8. **The website at the "declared" level.** *Done when:* `crates.openrattle.org/p/http/` shows versions, readme and declared parts, with the sentence on what the mark means.
9. **The "checked" level** and, if question 7 says so, a transparency log: each its own RFC.

# Soundness and the trusted base

**What becomes trusted.** In a build, one change, when step 5 lands: `crates.bzl` (trusted, `/rattle/bazel/`) gains `mirrors`, extra URLs tried in order. The SHA-256 check is the same line that decides. The index, validator, bot, copies (if any) and website are **not** in the trusted base. If all of them lied, a build would still prove every crate from its own source and refuse bytes that don't match the lock. A hijacked index can lead `add` and `update` to a hash of the attacker's choice, but can't change a lock that exists. The website can show a wrong "checked", which is why the levels are kept apart and "checked" names who checked.

**Why no false proof passes.** As in the RFC for packages, a package's crate goes through `rattle_library` with its source in your build and AnTT checks it. This RFC adds no other source of a verdict, and no mark from the website enters a build.

**Trusted paths touched.** The validator is under `.github/` and decides what merges into the index, so its PR carries a `## Soundness` section. So does the `mirrors` PR, which also adds a paragraph to `rattle/docs/THREAT_MODEL.md`: the index and website are outside the trusted base, and what a lock fixes.

# Drawbacks

- **Something new to run:** a repository, a bot, a Cloudflare Pages project, and a flat set of names that invites squats. No server, but a maintainer. Copies, if they ever come, are a duty (storing, taking down).
- **One operator.** Until a transparency log exists, the operator can show different files to different people.
- **GitHub is the identity.** Someone without an account can't publish.
- **Latency and lapse.** A version appears after the next bot run; scheduled workflows lapse after 60 days without activity.
- **A list of hosts** keeps authors on other hosts out until a maintainer adds one, and fails closed when GitHub moves its download host.
- **V7 needs Bazel in CI,** slower to start than a script (not measured).

# Alternatives

- **A server with a database,** as crates.io has: tokens, counts, a search API, but it must be run, secured, paid for, and can be down.
- **No index (`cargo rattle add URL`),** which is where Zig is ([prior art](0157-packages.md#prior-art)) and where `cargo rattle` is today. Nobody can find anything. It stays possible: a lock never needs the index.
- **Doing nothing:** users copy URLs and hashes by hand.
- **A Bazel registry,** declined by the RFC for packages (it brings Bazel code that runs). **Git tags of the author's repository,** as `rattle-pm` does. No central place for a name, no owner of a name, and a tag can move. A hash covers that for one program, not the first user.
- **Mutable lines,** as on crates.io: a yank is an edit. Appends give the prefix rule for free.
- **`pull_request_target`:** faster, but blocked by default in public repositories and forbidden by this repository's own test.

# Prior art

| System | What we take | What we don't |
|---|---|---|
| [crates.io sparse index](https://doc.rust-lang.org/cargo/reference/registry-index.html) | A file per package over HTTPS, a JSON object per line, a checksum, ETag caching, "each version only appears once" | Lines that change (`yanked`); a server that keeps a Git index in step |
| [Go modules](https://go.dev/ref/mod) and [checksum database](https://go.dev/blog/module-mirror-launch) | A version's content never changes; retraction keeps builds working; an untrusted proxy | The Merkle tree, for now. It answers "the operator shows different files" |
| [crates.io policies](https://rust-lang.github.io/rfcs/3463-crates-io-policy-update.html) (RFC 3463) | First come, first served; takeover by the owner's agreement; no deletion by owners, "to keep the registry as immutable as possible" | Owners deleting a crate. We never delete a record |
| This repository's [`automerge.yml`](../.github/workflows/automerge.yml) | A scheduled bot reading pull requests as git data; numeric ids; off switches | Its rule that owned paths never merge |
| [rattlebell](https://github.com/rattlebell/rattlebell) | Nothing yet | An independent "security-first package manager and registry" with its own CLI, `bell`. I read only its README. Not an index for `cargo rattle` |

**Coordination.** The [`rattle-pm`](https://github.com/Zdgsd/rattle-pm) README (the prototype that `stack/cargo-rattle` grew from) says it does not host a registry and that "The index (`cargo rattle add http`), publishing CI, and the website are the next steps (openrattleorg/rattle#405)". It plans no index of its own. Its open issue on a registry-independent proof-evidence receipt is where "checked" could take its format. The reader of the index in `stack/cargo-rattle` should be written with its author (step 2).

# Unresolved questions

For the maintainers, each with the default this RFC proposes.

1. **Where does the index live, and who creates it?** (#405, first question.) *Answered 2026-12-20 on #405:* "The index repository: done. `openrattleorg/crates-index` holds a README and the Apache-2.0 license. `main` is protected against force push and deletion, and the rule applies to admins too. The four rattle maintainers are invited with the maintain role, so `config.json`, `reserved.txt` and the workflow can come as its first pull requests." Steps 1 to 3 happened in this repository meanwhile.
2. **Which address?** (#405, second.) *Answered 2026-12-20 on #405,* first: "GitHub Pages, no Cloudflare project. Pages is on for `main` at https://openrattleorg.github.io/crates-index/. A `crates.openrattle.org` custom domain can come later; nothing in the format depends on it." Then, at 12:28 UTC: Cloudflare Pages, static files only, built by Cloudflare from `crates-index`, no key in GitHub; GitHub Pages only until that is connected; a `CNAME` for `crates.openrattle.org` is on `main`. So the site is at `crates.openrattle.org`, the index files at `/index/` below it, and `archives.openrattle.org` is not needed.
3. **Keep copies from the first merge?** (#405, third.) *Answered 2026-12-20 on #405:* "Copies of the archives: no R2 and no other paid storage. Anything we host goes on GitHub (Pages, or release assets if it comes to that). Until then `mirrors` stays empty." This is the fallback this question named: no copies, and an empty `mirrors`.
4. **Which rules on names and licenses?** Default: 3 to 32 characters in the index only, V2's confusable key, and a required SPDX `license` (declared, not verified) with the right to keep a copy.
5. **May the bot merge new names from accounts it has never seen?** Default: yes, within V2's limits, with a `hold` label and an off switch. Else a maintainer merges new names.
6. **Where does the validator live?** Default: `.github/scripts/`, an owned path in [CODEOWNERS](../.github/CODEOWNERS), so a maintainer reviews every change to the program that decides merges, with a `## Soundness` section, and the existing CI step `python3 -B -m unittest discover -s .github/scripts -p 'test_*.py'` (`antt.yml`) runs its tests. `stack/` has no owner, so the merge bot would merge a change there alone.
7. **What is left to later?** Default: all three of a transparency log; the "checked" level and its verifier (its own RFC); and a delay before `update` takes a version younger than N days, which needs a time that the bot writes into the record.

8. **Which hosts may a download ask?** Default: `hosts.txt` with `github.com` and `release-assets.githubusercontent.com`, grown by pull request (section 1). Without it, any public host on port 443 would do, and anyone who can open a pull request could make GitHub's runner ask it.
9. **A second download before merging?** Default: yes, job `recheck` on another runner; it costs one more download per merge. Else the merge job would trust `validate` alone.

# Revisions

- 2026-12-20: first draft.
- 2026-12-20: the maintainer's answers to questions 1 to 3 on #405 are recorded. The index repository exists; the site is at `crates.openrattle.org` on Cloudflare Pages, built from the repository by `build.sh`, static files only, with the index files at `/index/` (GitHub Pages serves `main` as it is until Cloudflare is connected); there are no copies for now, so `config.json` has no `archives` key, section 3 has no R2, and step 5 waits. Step 4 names what the read-only bot checks, V1 to V3, and what a maintainer still does by hand, V4 to V7.
- 2026-12-20: rules that the first reviews found missing, for the code that is not written yet and as checks for what is. Downloads: `https` on port 443 from `hosts.txt` only, public addresses by an allow rule, the checked address is the connected one, one time limit, a size limit, nothing before V1 to V3 pass, ten per account a day. V5: what a name may be, and the names of build files. V6: which fields must be equal. `requires` must exist at `main`. Job `recheck` before `merge`. A client takes the hash from the record only. Approvals for the exact head commit, the cap on new names counts open pull requests, who sets `hold`, the pin checked to be on `main`, `login` from GitHub and never linked, one spelling for a URL, and the characters of text. Questions 8 and 9.
- 2026-12-21: the site's address follows Rust's names: `crates.openrattle.org`, after `crates.io`, with `reserved.txt` holding `cargo`.
