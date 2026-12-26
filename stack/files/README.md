# files

Serves a folder of static files over [`server`](../server/README.md), with `ETag`, conditional requests and `Range`: the job of tower-http's `ServeDir`. Tracking: [#275](https://github.com/openrattleorg/rattle/issues/275) (part of [#69](https://github.com/openrattleorg/rattle/issues/69)).

```rust
use files::Files;
use http::router::Router;

let router = Files::new("public", "/static")?.mount(Router::new());
server::serve(std::net::TcpListener::bind("127.0.0.1:8080")?, router)?;
```

`GET /static/app.css` sends `public/app.css`. `Files::new(folder, prefix)` takes `""` for the whole site or a prefix such as `/static`; a prefix that starts with `//` or `/\` is refused. `serve_dotfiles(true)` turns the dotfile rule off. `mount` routes `GET` for the prefix and up to 16 names below it. `respond(&request)` is the same without a router, for a caller that wants to route itself.

The decisions are pure, in modules that never see the file system or the clock, and the part that touches the disk is small:

| Module | What it decides |
|---|---|
| `path` | Which names below the folder a request path means, or that it means nothing (404, or 400 for broken `%` coding) |
| `date` | HTTP dates (RFC 9110 section 5.6.7) in all three formats, as seconds, and back: re-exported from [`datetime`](../datetime/README.md) |
| `condition` | The `ETag` and `Last-Modified` of a file, and whether `If-Match`, `If-Unmodified-Since`, `If-None-Match`, `If-Modified-Since` and `If-Range` hold, in the order of section 13.2.2 |
| `range` | Which bytes a `Range` field asks for (section 14) |
| `mime` | The content type from the extension |
| `plan` | Status, fields and which bytes of the file, from a request and the file's length and time |
| `location` | Where the redirect from `/folder` to `/folder/` points: the same path with a slash added, the query kept, every control character, space, `#`, backslash and non-ASCII byte sent as `%XX` |
| `listing` | Encodes links and escapes labels for an optional folder listing |
| `serve` | Finds and opens the file, sends it in pieces. The only module with I/O |

## What it answers

| Request | Answer |
|---|---|
| `GET` or `HEAD` of a file | 200 with `Content-Type`, `X-Content-Type-Options: nosniff`, `ETag`, `Last-Modified`, `Accept-Ranges: bytes`, `Date` and the real `Content-Length`. `HEAD` has no body and does not read the file |
| `If-None-Match` or `If-Modified-Since` that holds | 304 with `ETag` and `Last-Modified`, no body |
| `If-Match` or `If-Unmodified-Since` that fails | 412 |
| One range, `bytes=2-5`, `bytes=2-` or `bytes=-3` | 206 with `Content-Range: bytes 2-5/20` and only those bytes. With `If-Range`, only if it still matches, else 200 with the whole file |
| A range that starts past the end, or `bytes=-0` | 416 with `Content-Range: bytes */20` |
| Several ranges, a malformed one, another unit, `Range` on `HEAD` | The whole file, 200 (section 14.2 lets a server ignore `Range`). Several ranges would need a multipart answer, and overlapping ones are a known way to make a server work hard |
| Any other method | 405 with `Allow: GET, HEAD` from `respond`. Through `mount`, only `GET` is routed, so `server` answers 405 with `Allow: GET` |
| A path that ends in `/` | The `index.html` below it. A folder without one is 404 unless `list_directories(true)` is on. `/folder` without the slash is 404 by default; with `redirect(true)` it answers 301 to `/folder/` when the folder has an `index.html` |
| A folder, a device, something that does not resolve | 404. A file the process may not read is 403 |

A `Range` is checked after the conditions (a 304 or 412 wins over it), and only for `GET`.

## What is never served

Every rule is checked on every system, so a site that works on Linux cannot be moved to Windows and open up:

- `..` in any spelling after one round of percent decoding (`%2e%2e`, `..%2f`), `.`, empty names (`//`, so no absolute path), names longer than 255 bytes, and paths longer than 4096 bytes.
- NUL and other control characters, backslash, and `: * ? " < > |`: no drive letter (`C:`), no alternate data stream (`a.txt::$DATA`).
- Names that end in a dot or a blank (Windows drops them) and the device names `CON`, `PRN`, `AUX`, `NUL`, `COM1` to `COM9`, `LPT1` to `LPT9`, `CONIN$`, `CONOUT$`, `CLOCK$`, with any extension.
- Decoding happens once: `%252e%252e` is a file called `%2e%2e`, not `..`. A `%` without two hex digits, or bytes that are not UTF-8, is a 400.

Two decisions, written down:

- **Dotfiles are hidden** (404, not 403, so the answer does not say whether the file exists): `.git`, `.env` and `.htpasswd` are more often secrets than content. `.well-known` as the first name is served (RFC 8615). `serve_dotfiles(true)` serves them all.
- **Links**: the real path of the file, every link resolved, has to lie under the real path of the folder, on each request. A link out of the folder is 404, a link inside it to another place inside it works, and a link inside to a hidden file does not (the dotfile rule applies to the real name too). Between the check and the open, someone who can write in the folder could swap a link; do not serve a folder that the people it is served to can write to. std has no `O_NOFOLLOW` walk, so this is not closed.

## The `ETag`, and what can go wrong

The tag is made from the length and the modification time in nanoseconds: `"2710-2ec3d2a1-0"`. A hash of the content would be better against edits that keep the time, but it means reading the whole file before the first byte goes out, for every request. The cost of the choice:

- A file that changes twice within one tick of the file system's clock (a millisecond on Linux, two seconds on FAT) and keeps its length keeps its tag.
- So a tag is weak (`W/`) while the file is younger than 2 seconds. A weak tag never matches `If-Match` or `If-Range` (they compare strongly), so then a resumed download starts again and a conditional write is refused, which is the safe way. `If-None-Match` compares weakly by the standard, so a cache can keep stale bytes of a file that was edited twice in one tick, until the next change. That is the price of not reading the file.

`Last-Modified` is never later than the clock (section 8.8.2.1), and a date used by `If-Range` counts only once the file has settled (section 8.8.2.2).

## Sending a large file

A file is never read whole. The head comes from the open handle (length and time are those of the file that is sent, not of another one put in its place after a `stat`), and the body goes out in pieces of at most 64 KiB.

`Response::streaming` is chunked and has no length. A file has a known length, so `stack/http` has a second constructor, `Response::streaming_sized(status, length, pieces)`: the head has `Content-Length: length`, the pieces are written as they are, also for HTTP/1.0 and for `HEAD`, and `server` checks that the pieces add up to exactly `length`. That is the whole change to `http` and `server`, with their tests and controls.

What if the file changes while it is sent? The 200 and its head are out by then, so nothing can be said in words. Instead the body is cut and the connection closed:

- It shrinks: the read ends early, the piece source gives an error, `server` stops without an end and closes the connection. The client has fewer bytes than `Content-Length` and knows the answer is incomplete. A client that resumes with `Range` and `If-Range` gets the new file whole, because the time changed.
- It grows: only the promised `length` bytes are sent, so the body is the file as it was when the head was made.
- If the first piece cannot be read, no head was sent yet and the answer is a clean 500.

## Content types

By the last extension, in any case. Text types say `charset=utf-8`; the files are expected to be UTF-8. Everything unknown is `application/octet-stream`, which a browser downloads and does not run, and every 200 and 206 says `nosniff`, so a browser does not guess better. `.html` and `.svg` can run script in the page: serve a folder you control, not one that users upload to.

## A folder that never changes

`Files::new(..)?.immutable(true)` is for a folder that [`assets`](../assets/README.md) wrote, where each name holds the hash of its bytes. Every 200, 206 and 304 for a file then says `Cache-Control: public, max-age=31536000, immutable` (RFC 8246), so a browser keeps it a year and does not ask again on reload. An error, a refusal or a 404 never says it: a missing file may appear with the next build. Do not turn it on for a folder whose files change under the same name.

## Redirects from /folder to /folder/

`Files::new(..)?.redirect(true)` answers a request for `/folder` (no trailing slash) with a 301 to `/folder/` when the folder holds an `index.html`. The query is kept, and the location is the same path with a slash added, with every control character, space, `#`, backslash and non-ASCII byte sent as `%XX`: `#` starts a fragment (RFC 3986 section 3.5) and a client would cut the target there, a backslash is not a URI character (RFC 3986 section 2.3) and a client reads it as a slash, and the controls are the bytes `Response::header` refuses in a value, so the field can always be sent. A `%` is never encoded, so an escape already in the path stays as it is; a prefix that starts with `//` or `/\` is refused, so the location can never point outside the site (never `//host` — a client reads a backslash as a slash, so `/\host` would be the same). A folder without an index, or the default without the option, answers 404 for the slash-less form. A path whose decoded form already ends in a slash (a raw `%2f`) already is the slash form: it names the `index.html` file and is answered like the slash form, never redirected to a double slash.

## Directory listings

`Files::new(..)?.list_directories(true)` shows an HTML listing at the mount prefix and at paths ending in a slash when there is no servable `index.html`. An index file takes precedence. The existing redirect option still redirects slash-less folders with an index. Use the trailing slash to reach a listing for a folder below the mount prefix.

Names are sorted by their UTF-8 spelling. A link for a folder ends in a slash. The same path and root rules apply to the entries. Listings omit dotfiles, `.well-known` too, and links to them, even with `serve_dotfiles(true)`; a folder whose name starts with a dot has no listing. Names that the server cannot address, including those without valid UTF-8, are omitted, and so are files and folders whose link would be refused. The page percent-encodes names in links and escapes their labels in HTML.

A folder with more than 1,000 disk entries gets a page saying it is too large to list, with no entries shown. The cap includes names that the listing would omit, so work stays bounded even when most names are hidden or unusable. Listing links also respect the mounted router's depth limit of 16 names. Generated listings do not use the file validators, range responses or immutable caching. The folder is read on the thread that answers the request, so on a slow disk a listing can keep other requests waiting.

## Not here

Compression and pre-compressed files, `Cache-Control` for an ordinary folder (set none: a browser may then cache for a tenth of the age that `Last-Modified` shows, and revalidates with the tag; `immutable(true)` below is for a folder whose names change with their bytes), and multipart `Range` answers. A middleware crate ([#276](https://github.com/openrattleorg/rattle/issues/276)) is the place for the first two.

## Checklist row

`server-static-files` in `FUNCTIONALITY-CHECKLIST.yaml` is done by this crate. The tests that prove it:

| Claim | Test |
|---|---|
| Nothing outside the folder | `dot_dot_in_any_spelling_never_leaves_the_folder`, `absolute_paths_nul_controls_and_backslashes_are_refused`, `windows_names_are_refused_on_every_system`, `a_link_that_leads_out_of_the_folder_is_not_followed_and_one_that_stays_in_is`, on Windows also `a_junction_that_leads_out_of_the_folder_is_not_followed_and_one_that_stays_in_is` |
| Dotfiles | `names_that_start_with_a_dot_are_hidden_except_well_known_first`, `a_link_inside_the_folder_cannot_reach_a_hidden_file` |
| Methods | `only_get_and_head_are_served_everything_else_is_405_with_allow` |
| Conditions and dates | `preconditions_are_evaluated_in_the_order_of_13_2_2`, `etags_compare_strongly_for_if_match_and_if_range_and_weakly_for_if_none_match`, `if_range_with_a_date_needs_an_exact_match_while_the_file_is_strong`, `http_dates_are_read_in_all_three_formats_and_written_in_one` |
| `ETag` | `a_file_changed_a_moment_ago_has_a_weak_etag_and_a_settled_one_a_strong_one`, `last_modified_is_never_later_than_now_or_before_the_epoch` |
| `Range` | `ranges_pick_the_bytes_the_standard_says`, `several_ranges_bad_ranges_and_other_units_get_the_whole_file`, `numbers_that_overflow_do_not_wrap_or_panic`, `one_range_is_206_with_content_range_and_an_unsatisfiable_one_416`, `range_is_for_get_only_and_comes_after_the_preconditions` |
| Large files | `a_file_is_sent_in_pieces_and_never_read_whole`, `a_file_that_shrinks_while_it_is_sent_is_an_error_and_one_that_grows_is_cut_at_its_length`, `a_file_that_shrinks_on_the_wire_gives_fewer_bytes_than_its_length_and_a_closed_connection` |
| `immutable(true)` | `an_immutable_folder_says_so_on_each_answer_with_the_file_and_only_there` |
| Redirects | `a_folder_with_an_index_redirects_to_its_slash_form_when_redirect_is_on`, `the_redirect_keeps_the_query_and_never_points_outside_the_site`, `the_redirect_works_under_a_prefix`, `redirect_does_not_reveal_a_hidden_folder`, `redirect_does_not_follow_a_link_that_leads_out`, `a_prefix_starting_with_two_slashes_is_refused`, `a_prefix_starting_with_a_slash_and_a_backslash_is_refused`, `a_hash_in_the_path_is_encoded_in_the_location`, `a_hash_in_the_query_is_encoded_in_the_location`, `a_query_that_could_end_its_line_is_encoded_in_the_location`, `a_prefix_with_a_control_is_encoded_in_the_location`, `a_backslash_in_the_query_and_in_a_prefix_is_encoded_in_the_location`, `a_space_and_non_ascii_in_the_path_are_encoded_in_the_location`, `a_path_that_decodes_to_a_trailing_slash_is_not_redirected`, `the_prefix_itself_is_not_redirected` |
| The whole, over a real socket | `files_are_served_over_a_real_socket_with_etag_range_and_conditions` |

```sh
stack/test.sh files
```

A path or a conditional field that a client sent never makes the server panic: a program built with Rattle aborts on a panic, so it would end the whole server. `no_part_of_the_file_server_can_panic_by_construction` scans `src/` with [`no-panic`](../no-panic/README.md).
