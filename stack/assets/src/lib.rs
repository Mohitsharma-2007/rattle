// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `assets`: a site's static files with their content in their names, so a
//! browser may keep each one for good. Issue #323.
//!
//! Owns: the hashed name of each file, the rewriting of the references in a
//! style sheet to the hashed names, taking out of a sheet what a browser does
//! not need (`css::minify`, when asked) and the same for a script
//! (`js::minify`), smaller copies of each picture at the widths a site
//! asks for (`Options::image_widths`, with `image`), the manifest from each
//! name to its hashed one, the `srcset` of a picture, the import map that
//! sends JavaScript modules to theirs, and writing it all into a folder. Never absorbs: serving the folder (`files`,
//! whose `immutable(true)` says the names never change), the pages that link
//! to the files.
//!
//! The properties it keeps, tested in `tests.rs`:
//! - a file's hashed name depends on its bytes alone, and a style sheet's
//!   on its bytes after its references are rewritten, so a changed image
//!   gives its sheet a new name too, and an unchanged site the same names;
//! - a reference in a sheet to a file of the folder is rewritten to the
//!   hashed name, relative to the sheet as before; one to a file that is not
//!   there, or above the folder, is an error rather than a broken page;
//! - only real references are rewritten: never a `url(` in a comment, in a
//!   string or in a longer name (the CSS tokenizer, `css`, decides);
//! - a minified sheet has the same tokens as the sheet it came from, with
//!   only comments and whitespace that mean nothing taken out, and what a
//!   browser keeps as written left as it is;
//! - a minified script has the same tokens as the script it came from,
//!   and keeps every line end where a semicolon could be inserted; a script
//!   that cannot be read with certainty is left as it is;
//! - a PNG or JPEG is written again at each width asked for that is less
//!   than its own, as `photo.800w.jpg`, and its own width names the file
//!   itself, so `srcset` lists every width; a picture this cannot read the
//!   same as a browser (`image::Error::Unsupported`) is left as it is, and
//!   one that is damaged, or a copy whose name another file has, is an
//!   error;
//! - sheets that import each other in a circle are an error, since no order
//!   of hashing exists for them;
//! - a name that needs escaping in a URL, or that could reach outside the
//!   folder, is refused, and nothing is written;
//! - each file is written beside its place and then moved there, and the
//!   manifest last, so a host never serves half a file or a manifest that
//!   names a file not yet written.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use image::Format;
use json::Value;

pub mod css;
pub mod js;

/// The manifest's file name in the output folder.
pub const MANIFEST: &str = "assets.json";

/// How many hex digits of the SHA-256 of a file's bytes go into its name:
/// 64 bits.
pub const HASH_DIGITS: usize = 16;

/// What can go wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetError {
    /// A file whose path needs escaping in a URL: anything but letters,
    /// digits and `-._~` in its names.
    BadPath { path: String },
    /// A folder reached through a link, which could lead in a circle.
    LinkedFolder { path: String },
    /// The output folder is the source folder, or one holds the other.
    Overlap,
    /// A file could not be read.
    Read { path: String, error: String },
    /// A file could not be written.
    Write { path: PathBuf, error: String },
    /// A style sheet names a file of the folder that is not there.
    Missing { sheet: String, reference: String },
    /// A style sheet names a file above the folder.
    Outside { sheet: String, reference: String },
    /// A reference whose `%` is not followed by two hex digits, or whose
    /// decoded bytes are not UTF-8.
    BadReference { sheet: String, reference: String },
    /// Style sheets that name each other in a circle, from the first back to
    /// itself.
    Circle { sheets: Vec<String> },
    /// A manifest that is not an object from plain paths to plain paths.
    BadManifest { reason: String },
    /// A PNG or JPEG that is damaged, so it could not be made smaller.
    Image { path: String, reason: String },
    /// A file whose name is also the name of a picture at a width, such as
    /// `photo.800w.jpg` beside `photo.jpg` when 800 is asked for.
    Clash { path: String },
}

/// Whether `path` names a file inside a folder that needs no escaping in a
/// URL: names of letters, digits and `-._~`, joined by `/`, none of them
/// empty, `.` or `..`.
pub fn plain_path(path: &str) -> bool {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~' | '/');
    !path.is_empty()
        && path.chars().all(safe)
        && !path.starts_with('/')
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Whether `prefix` is where a folder is served: `""` for the root of the
/// site, or a plain path after a `/`, such as `/assets`.
pub fn plain_prefix(prefix: &str) -> bool {
    prefix.is_empty() || prefix.strip_prefix('/').is_some_and(plain_path)
}

/// The first `HASH_DIGITS` hex digits of the SHA-256 of `bytes`.
pub fn digest(bytes: &[u8]) -> String {
    crypto::sha256(bytes)[..HASH_DIGITS / 2].iter().map(|b| format!("{b:02x}")).collect()
}

/// `path` with `hash` before the extension of its last name:
/// `css/app.css` becomes `css/app.HASH.css`, and `LICENSE`, `LICENSE.HASH`.
pub fn hashed_name(path: &str, hash: &str) -> String {
    let file = path.rfind('/').map_or(0, |i| i + 1);
    match path[file..].rfind('.') {
        Some(dot) if dot > 0 => format!("{}.{hash}{}", &path[..file + dot], &path[file + dot..]),
        _ => format!("{path}.{hash}"),
    }
}

/// The map from each file's path in the source folder to its hashed path,
/// both relative to their folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    names: BTreeMap<String, String>,
}

impl Manifest {
    /// The hashed path of `name`, if the folder had it.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.names.get(name).map(String::as_str)
    }

    /// Every name and its hashed path, in order of the names.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.names.iter().map(|(name, hashed)| (name.as_str(), hashed.as_str()))
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The URL of `name` when the output folder is served at `prefix`
    /// (`""` or such as `/assets`), or `None` if the folder had no such file
    /// or the prefix is not plain.
    pub fn url(&self, prefix: &str, name: &str) -> Option<String> {
        if !plain_prefix(prefix) {
            return None;
        }
        self.get(name).map(|hashed| format!("{prefix}/{hashed}"))
    }

    /// The `srcset` of the picture `name` when the output folder is served
    /// at `prefix`: the URL of each width it was written at, its own
    /// included, smallest first, such as `/assets/photo.480w.HASH.jpg 480w,
    /// /assets/photo.HASH.jpg 1200w`. `None` if the folder had no such
    /// picture, it was built with no `image_widths`, or the prefix is not
    /// plain.
    pub fn srcset(&self, prefix: &str, name: &str) -> Option<String> {
        if !plain_prefix(prefix) || !self.names.contains_key(name) {
            return None;
        }
        let file = name.rfind('/').map_or(0, |i| i + 1);
        let dot = file + name[file..].rfind('.').filter(|&dot| dot > 0)?;
        let (stem, ext) = (&name[..dot + 1], &name[dot..]);
        let mut widths: Vec<(u32, &str)> = self
            .names
            .range(stem.to_owned()..)
            .take_while(|(key, _)| key.starts_with(stem))
            .filter_map(|(key, hashed)| {
                let digits = key[stem.len()..].strip_suffix(ext)?.strip_suffix('w')?;
                let plain = !digits.is_empty() && !digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit());
                Some((digits.parse().ok().filter(|_| plain)?, hashed.as_str()))
            })
            .collect();
        if widths.is_empty() {
            return None;
        }
        widths.sort();
        Some(widths.iter().map(|(w, hashed)| format!("{prefix}/{hashed} {w}w")).collect::<Vec<_>>().join(", "))
    }

    /// An import map (the text of a `<script type="importmap">`) that sends
    /// each module of the folder (`.js`, `.mjs`, and `.css` and `.json`,
    /// which can be imported too) to its hashed URL when the output folder is
    /// served at `prefix`. A module then imports `./util.js` as it always
    /// did, and gets the hashed one, with no change to its text. `None` if
    /// the prefix is not plain. The text needs no escaping in HTML: every
    /// path in it is plain.
    pub fn import_map(&self, prefix: &str) -> Option<String> {
        if !plain_prefix(prefix) {
            return None;
        }
        let module = |name: &str| [".js", ".mjs", ".css", ".json"].iter().any(|ext| name.ends_with(ext));
        let imports = self
            .iter()
            .filter(|(name, _)| module(name))
            .map(|(name, hashed)| (format!("{prefix}/{name}"), Value::String(format!("{prefix}/{hashed}"))))
            .collect();
        Some(json::encode(&Value::Object(vec![("imports".to_owned(), Value::Object(imports))].into())))
    }

    /// The manifest as JSON: an object from each name to its hashed path.
    pub fn to_json(&self) -> String {
        let names = self.iter().map(|(name, hashed)| (name.to_owned(), Value::String(hashed.to_owned()))).collect();
        json::encode(&Value::Object(names))
    }

    /// A manifest from its JSON, as `to_json` writes it.
    pub fn from_json(text: &str) -> Result<Manifest, AssetError> {
        let bad = |reason: &str| AssetError::BadManifest { reason: reason.to_owned() };
        let Ok(Value::Object(entries)) = json::decode(text) else {
            return Err(bad("not a JSON object"));
        };
        let mut names = BTreeMap::new();
        for (name, hashed) in entries {
            let Value::String(hashed) = hashed else {
                return Err(bad(&format!("the value of {name:?} is not a string")));
            };
            if !plain_path(&name) || !plain_path(&hashed) {
                return Err(bad(&format!("{name:?} or {hashed:?} is not a plain path")));
            }
            names.insert(name, hashed);
        }
        Ok(Manifest { names })
    }

    /// The manifest in the file at `path`, such as `site/assets/assets.json`.
    pub fn read(path: &Path) -> Result<Manifest, AssetError> {
        let text = fs::read_to_string(path)
            .map_err(|e| AssetError::Read { path: path.display().to_string(), error: e.to_string() })?;
        Manifest::from_json(&text)
    }
}

/// Every file under `source`, by its path relative to it with `/` between
/// names, and its bytes. Names that start with a dot are left out, and so is
/// everything below them.
fn gather(source: &Path) -> Result<BTreeMap<String, Vec<u8>>, AssetError> {
    let mut found = BTreeMap::new();
    let mut folders = vec![(source.to_path_buf(), String::new())];
    while let Some((folder, relative)) = folders.pop() {
        let read = |e: std::io::Error| AssetError::Read { path: folder.display().to_string(), error: e.to_string() };
        let mut entries = fs::read_dir(&folder).map_err(read)?.collect::<Result<Vec<_>, _>>().map_err(read)?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = if relative.is_empty() { name.clone() } else { format!("{relative}/{name}") };
            let full = entry.path();
            let error = |e: std::io::Error| AssetError::Read { path: path.clone(), error: e.to_string() };
            if !plain_path(&path) || entry.file_name().to_str().is_none() {
                return Err(AssetError::BadPath { path });
            }
            let kind = entry.file_type().map_err(error)?;
            let meta = fs::metadata(&full).map_err(error)?;
            if meta.is_dir() {
                if kind.is_symlink() {
                    return Err(AssetError::LinkedFolder { path });
                }
                folders.push((full, path));
            } else if meta.is_file() {
                let bytes = fs::read(&full).map_err(error)?;
                found.insert(path, bytes);
            }
        }
    }
    Ok(found)
}

/// Whether `path` is a script, by its extension.
fn is_script(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ["js", "mjs", "cjs"].iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// Whether `path` is a style sheet, by its extension.
fn is_sheet(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("css"))
}

/// Whether `url` starts with a scheme, such as `data:` or `https:`
/// (RFC 3986 section 3.1).
fn has_scheme(url: &str) -> bool {
    match url.find(':') {
        Some(colon) => {
            let scheme = &url[..colon];
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        }
        None => false,
    }
}

/// `text` with each `%XX` decoded, or `None` if a `%` lacks its two hex
/// digits or the result is not UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// What a reference in a sheet points at.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// Not a file of the folder: empty, a fragment (`#id`), a path from the
    /// root of the site (`/x`), a network path (`//host/x`), or a URL with a
    /// scheme (`data:`, `https:`). Left as it is.
    Elsewhere,
    /// The file at `path` in the folder, with the `?query` or `#fragment`
    /// that followed it.
    File { path: String, rest: String },
}

/// What `reference`, found in the sheet at `sheet`, points at.
fn target(sheet: &str, reference: &str) -> Result<Target, AssetError> {
    if reference.is_empty() || reference.starts_with(['#', '/']) || has_scheme(reference) {
        return Ok(Target::Elsewhere);
    }
    let split = reference.find(['?', '#']).unwrap_or(reference.len());
    let (path, rest) = reference.split_at(split);
    if path.is_empty() {
        return Ok(Target::Elsewhere);
    }
    let error = |make: fn(String, String) -> AssetError| make(sheet.to_owned(), reference.to_owned());
    let path = percent_decoded(path)
        .ok_or_else(|| error(|sheet, reference| AssetError::BadReference { sheet, reference }))?;
    let mut names: Vec<&str> = sheet.split('/').collect();
    names.pop();
    for name in path.split('/') {
        match name {
            "." => {}
            ".." => {
                if names.pop().is_none() {
                    return Err(error(|sheet, reference| AssetError::Outside { sheet, reference }));
                }
            }
            name => names.push(name),
        }
    }
    Ok(Target::File { path: names.join("/"), rest: rest.to_owned() })
}

/// The path of `to` relative to the folder of the file at `from`, both
/// relative to the same folder.
fn relative(from: &str, to: &str) -> String {
    let mut from: Vec<&str> = from.split('/').collect();
    from.pop();
    let to: Vec<&str> = to.split('/').collect();
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out: Vec<&str> = vec![".."; from.len() - same];
    out.extend(&to[same..]);
    out.join("/")
}

/// The references of a sheet that name files of the folder, with what each
/// names.
fn sheet_targets(
    sheet: &str,
    bytes: &[u8],
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<(css::Reference, String, String)>, AssetError> {
    let mut out = Vec::new();
    for reference in css::references(bytes) {
        let Ok(text) = String::from_utf8(reference.value.clone()) else {
            let reference = String::from_utf8_lossy(&reference.value).into_owned();
            return Err(AssetError::BadReference { sheet: sheet.to_owned(), reference });
        };
        if let Target::File { path, rest } = target(sheet, &text)? {
            if !files.contains_key(&path) {
                return Err(AssetError::Missing { sheet: sheet.to_owned(), reference: text });
            }
            out.push((reference, path, rest));
        }
    }
    Ok(out)
}

/// The JPEG quality smaller copies of pictures are written at, unless
/// `Options::jpeg_quality` says otherwise.
pub const JPEG_QUALITY: u8 = 82;

/// What `build_with` does beyond naming files by their content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// Take out of each style sheet what a browser does not need
    /// (`css::minify`), before it is hashed.
    pub minify_css: bool,
    /// Take out of each script (`.js`, `.mjs`, `.cjs`) what an engine does
    /// not need (`js::minify`), before it is hashed.
    pub minify_js: bool,
    /// The widths, in pixels, to write each PNG and JPEG at too, besides
    /// itself: `img/photo.jpg` 1200 pixels wide, with 480 and 960 asked
    /// for, also gives `img/photo.480w.jpg` and `img/photo.960w.jpg`, each
    /// hashed like any file, for `Manifest::srcset`. A picture is never made
    /// larger. None by default.
    pub image_widths: Vec<u32>,
    /// The quality, 1 to 100, of the smaller JPEG copies.
    pub jpeg_quality: u8,
}

impl Default for Options {
    fn default() -> Options {
        Options { minify_css: false, minify_js: false, image_widths: Vec::new(), jpeg_quality: JPEG_QUALITY }
    }
}

/// `path` with `.{width}w` before the extension of its last name:
/// `img/photo.jpg` at 800 becomes `img/photo.800w.jpg`.
pub fn width_name(path: &str, width: u32) -> String {
    hashed_name(path, &format!("{width}w"))
}

/// The format a picture's extension says it is in, if one this resizes.
fn picture_format(path: &str) -> Option<Format> {
    let (_, ext) = path.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some(Format::Png),
        "jpg" | "jpeg" => Some(Format::Jpeg),
        _ => None,
    }
}

/// The smaller copies of the pictures among `files`, by their names, and
/// the name of each picture at its own width with the file it names.
fn resized(
    files: &BTreeMap<String, Vec<u8>>,
    options: &Options,
) -> Result<(BTreeMap<String, Vec<u8>>, BTreeMap<String, String>), AssetError> {
    let mut copies = BTreeMap::new();
    let mut own = BTreeMap::new();
    let mut widths: Vec<u32> = options.image_widths.iter().copied().filter(|&w| w > 0).collect();
    widths.sort_unstable();
    widths.dedup();
    if widths.is_empty() {
        return Ok((copies, own));
    }
    for (path, bytes) in files {
        let Some(format) = picture_format(path) else { continue };
        let picture = match image::decode(bytes) {
            Ok((read, picture)) if read == format => picture,
            // A file a browser may show otherwise than this reads it, or
            // whose content is not what its name says: left as it is.
            Ok(_) | Err(image::Error::Unsupported(_)) => continue,
            Err(e) => return Err(AssetError::Image { path: path.clone(), reason: format!("{e:?}") }),
        };
        let taken = |name: &String, copies: &BTreeMap<String, Vec<u8>>, own: &BTreeMap<String, String>| {
            files.contains_key(name) || copies.contains_key(name) || own.contains_key(name)
        };
        let failed = |reason: &str| AssetError::Image { path: path.clone(), reason: reason.to_owned() };
        let name = width_name(path, picture.width());
        if taken(&name, &copies, &own) {
            return Err(AssetError::Clash { path: name });
        }
        own.insert(name, path.clone());
        for &width in widths.iter().filter(|&&w| w < picture.width()) {
            let name = width_name(path, width);
            if taken(&name, &copies, &own) {
                return Err(AssetError::Clash { path: name });
            }
            let height = image::resize::height_for(&picture, width);
            let small = image::resize(&picture, width, height).ok_or_else(|| failed("no smaller size"))?;
            let written = match format {
                Format::Png => image::png::encode(&small),
                Format::Jpeg => {
                    image::jpeg::encode(&small, options.jpeg_quality).ok_or_else(|| failed("too large for JPEG"))?
                }
            };
            copies.insert(name, written);
        }
    }
    Ok((copies, own))
}

/// The hashed paths of all files, sheets after the files they name, and the
/// bytes to write for each.
fn hash_all(files: &BTreeMap<String, Vec<u8>>, options: &Options) -> Result<BTreeMap<String, (String, Vec<u8>)>, AssetError> {
    let mut targets = BTreeMap::new();
    for (path, bytes) in files.iter().filter(|(path, _)| is_sheet(path)) {
        targets.insert(path.clone(), sheet_targets(path, bytes, files)?);
    }
    let mut done: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::new();
    for (path, bytes) in files.iter().filter(|(path, _)| !is_sheet(path)) {
        let minified = if options.minify_js && is_script(path) { js::minify(bytes) } else { None };
        let bytes = minified.unwrap_or_else(|| bytes.clone());
        done.insert(path.clone(), (hashed_name(path, &digest(&bytes)), bytes));
    }
    // Depth first, with the sheets on the way down kept to name a circle.
    for start in targets.keys() {
        let mut way: Vec<String> = Vec::new();
        visit(start, files, &targets, options, &mut done, &mut way)?;
    }
    Ok(done)
}

fn visit(
    sheet: &str,
    files: &BTreeMap<String, Vec<u8>>,
    targets: &BTreeMap<String, Vec<(css::Reference, String, String)>>,
    options: &Options,
    done: &mut BTreeMap<String, (String, Vec<u8>)>,
    way: &mut Vec<String>,
) -> Result<(), AssetError> {
    if done.contains_key(sheet) {
        return Ok(());
    }
    if let Some(at) = way.iter().position(|seen| seen == sheet) {
        let mut sheets = way[at..].to_vec();
        sheets.push(sheet.to_owned());
        return Err(AssetError::Circle { sheets });
    }
    way.push(sheet.to_owned());
    let references = &targets[sheet];
    for (_, path, _) in references {
        if is_sheet(path) {
            visit(path, files, targets, options, done, way)?;
        }
    }
    way.pop();
    let bytes = &files[sheet];
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    for (reference, path, rest) in references {
        out.extend_from_slice(&bytes[at..reference.start]);
        let url = css::quoted(&format!("{}{rest}", relative(sheet, &done[path].0)));
        if reference.unquoted {
            out.extend_from_slice(format!("url({url})").as_bytes());
        } else {
            out.extend_from_slice(url.as_bytes());
        }
        at = reference.end;
    }
    out.extend_from_slice(&bytes[at..]);
    if options.minify_css
        && let Some(minified) = css::minify(&out)
    {
        out = minified;
    }
    done.insert(sheet.to_owned(), (hashed_name(sheet, &digest(&out)), out));
    Ok(())
}

/// Write `bytes` beside `path` and move them into place.
fn put(path: &Path, bytes: &[u8]) -> Result<(), AssetError> {
    let error = |e: std::io::Error| AssetError::Write { path: path.to_path_buf(), error: e.to_string() };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(error)?;
    }
    let mut beside = path.as_os_str().to_owned();
    beside.push(".partial");
    let beside = PathBuf::from(beside);
    fs::write(&beside, bytes).map_err(error)?;
    fs::rename(&beside, path).map_err(|e| {
        let _ = fs::remove_file(&beside);
        error(e)
    })
}

/// Copy every file under `source` into `output` under its hashed name, with
/// the references in its style sheets rewritten, and write `assets.json`
/// there last. Files of earlier builds in `output` are left, so a page that
/// is still open keeps finding the files it names.
pub fn build(source: &Path, output: &Path) -> Result<Manifest, AssetError> {
    build_with(source, output, Options::default())
}

/// `build`, and what `options` asks for too.
pub fn build_with(source: &Path, output: &Path, options: Options) -> Result<Manifest, AssetError> {
    let read = |path: &Path| {
        let path = path.to_path_buf();
        move |e: std::io::Error| AssetError::Read { path: path.display().to_string(), error: e.to_string() }
    };
    let source = fs::canonicalize(source).map_err(read(source))?;
    fs::create_dir_all(output).map_err(|e| AssetError::Write { path: output.to_path_buf(), error: e.to_string() })?;
    let output = fs::canonicalize(output).map_err(read(output))?;
    if source.starts_with(&output) || output.starts_with(&source) {
        return Err(AssetError::Overlap);
    }
    let mut files = gather(&source)?;
    let (copies, own) = resized(&files, &options)?;
    files.extend(copies);
    let hashed = hash_all(&files, &options)?;
    for (hashed_path, bytes) in hashed.values() {
        put(&output.join(hashed_path), bytes)?;
    }
    let mut names: BTreeMap<String, String> = hashed.into_iter().map(|(name, (hashed, _))| (name, hashed)).collect();
    for (name, picture) in own {
        names.insert(name, names[&picture].clone());
    }
    let manifest = Manifest { names };
    put(&output.join(MANIFEST), manifest.to_json().as_bytes())?;
    Ok(manifest)
}

#[cfg(test)]
mod tests;
