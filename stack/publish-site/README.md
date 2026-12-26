# publish-site

Sends a folder of static files, such as the pages that
[`ui-server`](../ui-server/README.md) writes, to S3-compatible storage behind a
CDN. Only the files that changed are sent.

## Read this first

This is plain Rust, **tested and not proved**, and it has had **no outside
review**. The tests publish to a store in memory and to a bucket on this machine
that checks each signature. It has never run against a real service with an
account.

```sh
export AWS_ACCESS_KEY_ID=... AWS_SECRET_ACCESS_KEY=...
publish_site out s3.eu-central-1.amazonaws.com eu-central-1 my-site roots.pem
```

The arguments are the folder, the endpoint, the region, the bucket and a PEM
file with the root certificates to trust, then a prefix for the keys if the site
is not at the root of the bucket. [`object-store`](../object-store/README.md)
lists the endpoint and the region of each service. A certificate in the file that
[`x509`](../x509/README.md) cannot read is skipped, so a system's own list can be
used; if none is left, that is an error. The program prints each file
it sent, and ends with an error if one could not be sent.

## What each file is stored with

| Field | Value |
|---|---|
| `Content-Type` | From the extension, by the table of [`files`](../files/README.md); `application/octet-stream` for one it does not know |
| `Cache-Control` | `public, max-age=31536000, immutable` when the name holds the hash of the file's own bytes, as [`assets`](../assets/README.md) writes it; `no-cache` for every other file, so a browser asks each time whether it changed |
| `x-amz-meta-mark` | The SHA-256 of the two fields above and the bytes. The next run reads it (`HEAD`) and sends the file only if it is another |

## The properties it keeps

Tested in `src/tests.rs`:

- a second run sends only what changed; a new content type or cache time is a
  change;
- pages (`.html`) go after every picture, font, style sheet and script, the start
  page after the other pages, and `.xml` (a site map, a feed) at the end, so no
  page names a file that is not there yet;
- the first error stops the run, and running it again sends the rest;
- a store that refuses to say whether it has a file is an error, not an empty
  store;
- a link, a name that cannot be a key and a file over 10 MiB are refused before
  anything is sent;
- names that start with a dot (`.git`, `.env`) are left out and listed;
  `.well-known` at the top is sent.

## What the bucket and the CDN need

- The key needs the right to read and write objects. On AWS it also needs
  `s3:ListBucket`: without it the answer for a file that is not there yet is
  `403`, not `404`, and the run stops at the first file.
- `about/index.html` is served at `/about/` only if the host adds
  `index.html` to a path. That, the page for a `404` and who may read the bucket
  are settings of the bucket or the CDN; this program changes none of them.
- A CDN that is set to keep files longer than `Cache-Control` says goes on
  serving the old pages until its cache is cleared.

## Not here yet

- Deleting: an object whose file is gone stays, so a page that a browser still
  has open keeps its old style sheet. Delete old ones by hand.
- Clearing the cache of a CDN.
- Temporary credentials (a session token), and files over 10 MiB.
- Uploads side by side: each file is one request, or two if it changed, one
  after the other.
