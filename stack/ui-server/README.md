# ui-server

Serves the pages of a [`ui-state`](../ui-state/README.md) app from the server, each with its own status ([#332](https://github.com/openrattleorg/rattle/issues/332)).

```rust
let router = Router::new()
    .route("GET", "/api/status", status)   // your own routes come first
    .fallback(ui_server::pages::<Page>()); // every other GET is a page
```

| Request | Answer |
|---|---|
| A path a route matches | 200 and the route's page |
| A path no route matches (or a parameter it cannot read) | 404 and `Route::not_found` with the path |
| A route whose `render` returns `PageError` | The error's status (400 to 599; anything else is 500) and the route's `error_view` |
| A route whose `Route::redirect` returns another | 302 with `Location` where the redirects end; a loop is 500 |
| A method other than GET or HEAD | 405 with `Allow: GET, HEAD` |

Each page is a whole document, as `text/html; charset=utf-8`, made by [`ui::head::render_document`](../ui/README.md#the-document-head): the title, meta entries, links and scripts the page's components set go into `<head>`, and the rest is the body. Text in the page is escaped by `ui`.

A page's code runs in the browser too, once its app starts there. Mark what only this server may have with [`ui::server_only!`](../ui/README.md#code-that-only-the-server-has) and build the server with `--cfg rpc_server`.

## A static site

`ui_server::site` writes the same pages to files for any static host ([#333](https://github.com/openrattleorg/rattle/issues/333)):

```rust
let mut site = Site::new("public");
site.build(&[Page::Home, Page::About, Page::News], now)?; // public/index.html, public/about/index.html, ...
site.regenerate(&Page::News, now)?;                       // on demand: only that file, and only if it changed
for link in site.due(now, 3600) { /* on a schedule: pages older than an hour */ }
```

The link `/a/b` is `DIR/a/b/index.html`. A page is written only when its bytes change, so a regenerated page leaves every other file, and its own file when nothing changed, untouched. A page is written beside its file and then moved into place, so a host never serves half a page. A route a static host could not answer from a file is an error that names its link and writes nothing: a status other than 200, a redirect, a query, or a segment that cannot be a folder name (`..`, or one holding `/`).

## Tests

From the repository root:

```sh
stack/test.sh ui-server
```

The test suite starts a server on a loopback port and asks it for pages with `client`: an unknown path, a failed page, a mistaken success status, the program's own route, a POST, two pages with their own titles and descriptions, a moved route and a redirect loop. `a_three_page_site_builds_to_files_and_one_page_regenerates_alone` builds a site to a temporary folder, regenerates one page and checks that only its file changed, and that pages with no static answer are refused. Seven controls in `controls.py` check that the tests catch a wrong status, a dropped query, a page answered to POST, a description that stays the layout's and a redirect to the old path; five more catch a page rewritten when only its length matches, a schedule off by one, an error page written, a `..` folder and a page's time not updated.

A page answer returns a 500 and never panics, even when a route hands it a header value that is refused: a program built with Rattle aborts on a panic, so one such request would end the whole server. `no_page_answer_can_panic_by_construction` scans `src/` with [`no-panic`](../no-panic/README.md).
