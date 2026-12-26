# Resolving a shared dependency

[resolver.json](resolver.json) gives clients the same inputs and expected results
for [package resolution](../../../rfcs/0157-packages.md#versions). Each case
starts with a fresh index, cache, and program. Different cases may assign
different bytes to the same example URL. No downloads are needed.

1. Start with `manifest` as the program's `Rattle.json` and request `add` by name.
2. Read `index` as a schema 1 [package index](../../../rfcs/0554-package-index.md).
   Each key names a package. Its array holds the records in file order.
3. On success, compare the whole resulting `Rattle.json` with `lock` as JSON,
   ignoring object key order. This check does not read `Rattle.lock.json`.
   Copy the selected version, URL, and SHA-256
   from each version record. The URLs are placeholders for resolution only.
4. On `refusal`, identify the package and both parents' requirements in the
   diagnostic and leave the original manifest unchanged. Wording can vary.

In `minimum`, alpha needs shared 1.2.0 and bravo needs 1.4.0. The least
compatible choice is 1.4.0 even though 1.5.0 is live. `higher-first` swaps
the parents' requirements. `reversed-index` changes only the order in
which the packages appear. Both must still select shared 1.4.0.

Compare version components as numbers. Within major version zero the
minor versions must also match, so 0.2.0 and 0.3.0 conflict.

**Proposed decision for [#405](https://github.com/openrattleorg/rattle/issues/405#issuecomment-7889306376).**
If the minimum is yanked, take the next live compatible version
(`yanked-minimum`). Refuse if none exists (`exhausted`), even when a
newer major version is available. These examples cover new resolution.
An existing lock can still name a yanked version.
