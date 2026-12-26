//! The content type of a file, from its extension.
//!
//! Owns: `content_type`, one small table.
//! Never absorbs: looking inside the file. That is what a browser does when
//! it is allowed to "sniff", and `serve` forbids it (`X-Content-Type-Options:
//! nosniff`), so a file is only ever what its extension says.
//! The properties it keeps, tested in `tests.rs`: the last extension decides,
//! in any case; text types say `charset=utf-8` (the files are expected to
//! be UTF-8: a file in another encoding must not be served as text from here);
//! a name with no known extension is `application/octet-stream`, which a
//! browser downloads and never runs, the honest answer for "I do not know".
//!
//! `html` and `svg` can run script in the page that opens them. Serve a
//! folder you control, not one that users upload to, from the site's own origin.

const TYPES: &[(&str, &str)] = &[
    ("html", "text/html; charset=utf-8"),
    ("htm", "text/html; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("json", "application/json"),
    ("webmanifest", "application/manifest+json"),
    ("map", "application/json"),
    ("txt", "text/plain; charset=utf-8"),
    ("md", "text/markdown; charset=utf-8"),
    ("csv", "text/csv; charset=utf-8"),
    ("xml", "application/xml"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("ico", "image/x-icon"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
    ("pdf", "application/pdf"),
    ("wasm", "application/wasm"),
    ("zip", "application/zip"),
    ("gz", "application/gzip"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("ogg", "audio/ogg"),
    ("mp4", "video/mp4"),
    ("webm", "video/webm"),
];

/// What a file called `name` is served as.
pub fn content_type(name: &str) -> &'static str {
    let Some((_, extension)) = name.rsplit_once('.') else { return "application/octet-stream" };
    TYPES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension))
        .map_or("application/octet-stream", |(_, content_type)| content_type)
}
