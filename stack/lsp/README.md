# lsp

A language server for Rattle source files, `.rt` and `.rs` (issue
[#1163](https://github.com/openrattleorg/rattle/issues/1163)). An editor starts
the `lsp` program and speaks the
[Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
with it over standard input and output. AnTT files have
[a server of their own](../../antt/docs/editor-setup.md).

| Feature | Where the answer comes from |
|---|---|
| Errors and warnings as you type | A command that you give, such as a step of the `rattle` compiler |
| Go to definition | The text of the crate, by names and scopes |
| Hover: the declaration and its doc comment | The same |
| Completion: variables, items, fields, methods, variants, keywords | The same |
| Find references | The same, over the workspace if the name is public |
| Document symbols: fields in their type, methods in their `impl` | The text of the file |
| Rename | The same as references, and only where no place is in doubt |

## Errors

Put the command after `--`:

```
lsp -- rattle mir src/lib.rt --crate-name hello --output {out} --interface /path/to/core.interface
```

- It runs when typing pauses for 300 ms. A further change stops it and starts
  again.
- It runs in a copy of the workspace that has the editor's text of each open
  file, so nothing has to be saved. All other files are links, so the copy is
  cheap, but a command that writes to one of them writes to your workspace.
- `{out}` is a file that is thrown away with the copy.
- It reads what the compiler prints: `error: MESSAGE` or
  `error[CODE]: MESSAGE`, then ` --> FILE:LINE:COLUMN`.
- The command comes from your editor's settings alone. Nothing in a workspace
  can choose what runs, but the command itself reads the workspace's files.

Without a command, everything else still works.

## What it reads

The files below the workspace's folder, and what the editor has open. A request
about any other path gets no answer, also if a link in the workspace leads
there. Of an open file outside the workspace, the files beside it are not read.
Hidden folders, `target`, `node_modules` and links are not searched.

For a type parameter like `T` in `fn id<T>(x: T) -> T`, it looks in the nearest
function, impl, trait or type that declares it. Completion offers these parameters
inside that item.

## Rename

A rename changes the text of one crate, so it must not guess. It is refused, with
the place and the reason, as soon as one place is in doubt:

- a field or method of a value, as in `p.x`, whose type only the compiler knows;
- a name with several declarations, or one that belongs to a trait;
- a type parameter, or a name that could also mean one;
- `P { x }`, which is a field and a variable at once, and `"{x}"` in a string;
- a name that a contract, a proof, a spec, an attribute or a macro's rule has;
- a name that another crate of the workspace has;
- a new name that is already used in one of the files that would change;
- a file that has the name, but is not UTF-8 or behind a link, which can make it
  part of another crate too;
- a file longer than 8 MiB, a folder that can't be opened, or more than 20,000
  files, as nobody can tell whether the name is there;
- a file outside the workspace, or one that the editor has open by another path
  (through a link, or with other capitals), as its unsaved text could be lost.

The answer has the version of each open file, so that the editor can refuse it if
you have typed since. An editor that can't take versions gets the changes alone.

Expect a refusal for most fields and for many methods. A name that only a macro's output has is not seen, so build the
crate after a rename.

## What it does not know

It has no types. `x.len` therefore leads to every field and method `len` of the
crate, and completion after `x.` offers those of all types; after `self.` and
`Self::` only the type's own. Items that a macro writes, names renamed with `as`
and lifetime and const parameters are not found. When the crate has no such
name, the rest of the workspace is searched. The check needs symbolic links,
so it runs on macOS and Linux only.

For the same reason references show each place that has the name and could mean
it, which can be too many. Better answers need three things that no step of
`rattle` prints today: where each name was declared, the type of each
expression, and which name of AnTT each name in a contract or proof stands for.

## Use it in an editor

Build it: `STACK_OUT=DIR stack/test.sh lsp` leaves the program at `DIR/lsp`. Open
the folder that the check command's paths start from. The settings below run a
program, so they belong in your own settings and not in a project's.

### VS Code

[editor/](editor) is an extension without dependencies. It gives `.rt` files
highlighting, and starts the program for errors, hover, go to definition,
find references and completion. To try the unpublished extension, run:

```
code --extensionDevelopmentPath=/path/to/rattle/stack/lsp/editor /path/to/project
```

In your user settings:

```json
"rattle-lsp.path": "/path/to/DIR/lsp",
"rattle-lsp.check": ["rattle", "mir", "src/lib.rt", "--crate-name", "hello", "--output", "{out}", "--interface", "/path/to/core.interface"]
```

A workspace's settings can't change these two, and the program doesn't start in
a workspace that you have not trusted. Without a path there is only
highlighting. The command **Rattle language server: Restart** starts the program
again after you have built it, and its messages are in the output **Rattle
language server**. With more than one folder in a window, the first is the
workspace. A contract's AnTT gets a few colors only.

The Outline view shows the declarations in the open file, with fields under
their type and methods under their `impl`. Select a name to jump to it.

### Editors that take a command

To see errors, add `--` and the check command to the program's arguments.

Neovim 0.11, in `init.lua`:

```lua
vim.filetype.add({ extension = { rt = "rattle" } })
vim.lsp.config("rattle", { cmd = { "/path/to/DIR/lsp" }, filetypes = { "rattle" }, root_markers = { ".git" } })
vim.lsp.enable("rattle")
```

Helix, in `languages.toml`:

```toml
[language-server.rattle]
command = "/path/to/DIR/lsp"

[[language]]
name = "rattle"
scope = "source.rattle"
file-types = ["rt"]
roots = [".git"]
comment-token = "//"
language-servers = ["rattle"]
```

Emacs, with Eglot:

```elisp
(define-derived-mode rattle-mode prog-mode "Rattle")
(add-to-list 'auto-mode-alist '("\\.rt\\'" . rattle-mode))
(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs '(rattle-mode "/path/to/DIR/lsp")))
```

Any other editor needs the same three things: the path, the ending `.rt` and the
folder.

Nothing here is proved. Tests: `stack/test.sh lsp`. Negative controls:
`stack/controls.py lsp`.
