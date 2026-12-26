# cloud-save

Saves that follow a person from one device to the next: a game's progress, an app's settings, a document. Tracking: [#1434](https://github.com/openrattleorg/rattle/issues/1434). It is the shared interface that an app is written against, and the first service behind it: your own server, with the people who sign in there through [`session`](../session/README.md).

On the server:

```rust
let folder = Arc::new(Folder::open(Path::new("/var/lib/game/saves"), Limits::default(), clock)?);
let who = cloud_save::by_session(keys, "__Host-session", policy, sessions, clock);  // or a function of your own
let router = cloud_save::routes(router, folder, who);
```

In the app:

```rust
let saves = Remote::new("https://game.example", ("Cookie", &session_cookie), options)?;

let versions = saves.load("slot-1")?;        // none, one, or several when devices saved at once
let seen = vec![versions[0].info.id.clone()];
let saved = saves.save("slot-1", &bytes, &seen)?;
if saved.conflict() {
    // Another device saved something this one has not seen. Load them all, let the
    // person choose or join them, and save the result with all of their ids as `seen`.
}
```

An app takes `&dyn Saves`, so where the saves are kept is one line of it. `Folder::of(person)` is the same interface on the server itself.

## What it keeps

- **Nothing is lost in silence.** A save replaces the versions its device had seen and no other. When two devices saved at once, both versions stay and both devices find both. `delete` leaves what the device had not seen.
- **Sending a save again is safe.** When the answer was lost, the same call gives the same version, not a conflict, also when another device has gone on from it.
- **A cut upload changes nothing.** Each upload carries its SHA-256 (`Content-Digest`, RFC 9530), and a body that doesn't fit is refused. On the disk a save is written beside the old one, flushed and then renamed over it.
- **A person reaches only their own saves.** The person comes from the session, never from the address, so no address names another person's save.
- **Limits.** By default 256 KiB in a save and 16 slots; you set both, and a save has at most `server::MAX_BODY`. A slot holds at most 8 versions that wait for a choice. So one person takes at most size × slots × 8 of the disk, and what describes the versions.
- **A damaged file is told.** Each version is checked against its digest when it is read. A slot that doesn't fit is still in `list`, and `load`, `save` and `delete` say `Damaged` and leave it as it is.
- **The sign-in stays secret.** `Remote` takes `https://` only, and plain `http://` for this machine; it follows no redirect, and the cookie or token is in no error.
- **Another site can't save with the person's cookie.** A change needs the `Save-Seen` field, which a browser doesn't send for a page of another site unless your server allows it.

## What it is not

- **Not a merge.** A save is bytes to this crate. Only the app or the person can join two of them.
- **One process for one folder.** The locks are in memory. With several servers, send each person to the same one.
- **Not encrypted on the disk, and not a backup.** Whoever reads the folder reads the saves. A damaged slot needs you: put back its file from a backup, or remove it.
- **No limit on how often.** Put [`middleware`](../middleware/README.md)'s limit in front of the routes.
- **No other service yet.** Google, Apple, Microsoft and Steam are tracked in [#1435](https://github.com/openrattleorg/rattle/issues/1435), [#1436](https://github.com/openrattleorg/rattle/issues/1436), [#1437](https://github.com/openrattleorg/rattle/issues/1437) and [#1438](https://github.com/openrattleorg/rattle/issues/1438).
- **Tested, not proved, and with no outside review.** `stack/test.sh cloud-save` runs two devices against a real server with real sessions and files. `stack/controls.py cloud-save` plants a bug in each guard and requires that its test fails.
