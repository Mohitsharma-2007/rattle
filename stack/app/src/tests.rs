// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::path::PathBuf;

use http::request::{parse, Parsed};
use http::router::Found;

use crate::args::{self, Command};
use crate::doctor::{self, Answer, Ask, State, System};
use crate::{complete, package, page, run, template, watch};

mod deb;
mod msi;
mod rpm;

/// A fresh empty folder under the system's temporary folder.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn parsed(line: &str) -> Result<Command, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    args::parse(&words)
}

#[test]
fn a_command_line_means_one_command_or_is_refused() {
    assert_eq!(parsed(""), Ok(Command::Help));
    assert_eq!(parsed("help"), Ok(Command::Help));
    assert_eq!(parsed("doctor"), Ok(Command::Doctor));
    assert_eq!(parsed("new shop"), Ok(Command::New { name: "shop".into() }));
    assert_eq!(parsed("serve"), Ok(Command::Serve { dir: ".".into(), port: args::DEFAULT_PORT }));
    assert_eq!(parsed("serve shop --port 9000"), Ok(Command::Serve { dir: "shop".into(), port: 9000 }));
    assert_eq!(parsed("serve --port 1 shop"), Ok(Command::Serve { dir: "shop".into(), port: 1 }));
    assert_eq!(parsed("serve --port 65535"), Ok(Command::Serve { dir: ".".into(), port: 65535 }));
    assert_eq!(parsed("bundle"), Ok(Command::Bundle { dir: ".".into(), out: None }));
    assert_eq!(parsed("bundle shop --out site"), Ok(Command::Bundle { dir: "shop".into(), out: Some("site".into()) }));
    assert_eq!(parsed("completions fish"), Ok(Command::Completions { shell: complete::Shell::Fish }));
    for refused in [
        "completions",
        "completions tcsh",
        "completions bash zsh",
        "build",
        "help me",
        "doctor shop",
        "doctor --fix",
        "new",
        "new --force",
        "new shop extra",
        "serve --port",
        "serve --port 0",
        "serve --port 65536",
        "serve --port -1",
        "serve --port 80x",
        "serve --port 1 --port 2",
        "serve a b",
        "serve --out x",
        "bundle --out",
        "bundle --out a --out b",
        "bundle a b",
        "bundle --port 1",
    ] {
        assert!(parsed(refused).is_err(), "{refused:?} was taken");
    }
}

#[test]
fn only_plain_lowercase_names_are_valid() {
    for good in ["a", "shop", "my-shop", "app2", "a-b-c", &"a".repeat(template::MAX_NAME)] {
        assert!(template::valid_name(good), "{good:?}");
        assert!(template::files(good).is_some(), "{good:?}");
    }
    for bad in ["", "Shop", "2app", "-shop", "shop-", "my_shop", "my shop", "../x", "a/b", ".", "é", "<b>", &"a".repeat(template::MAX_NAME + 1)] {
        assert!(!template::valid_name(bad), "{bad:?}");
        assert!(template::files(bad).is_none(), "{bad:?}");
    }
}

/// The page shows its button while the scripts still load: a click then would be lost.
#[test]
fn the_starter_button_can_be_pressed_only_once_its_script_listens() {
    let files = template::files("shop").unwrap();
    let text = |name: &str| files.iter().find(|(path, _)| *path == name).unwrap().1.as_str();
    assert!(text("index.html").contains("<button id=\"count\" type=\"button\" disabled>"));
    let script = text("assets/app.js");
    assert!(script.find("button.addEventListener(\"click\"").unwrap() < script.find("button.disabled = false;").unwrap());
}

#[test]
fn new_refuses_a_bad_name_or_an_existing_folder_and_writes_nothing() {
    let parent = folder("new-refuses");
    assert!(run::create(&parent, "../escape").is_err());
    assert!(run::create(&parent, "Bad").is_err());
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 0, "a refused name wrote something");
    fs::create_dir(parent.join("taken")).unwrap();
    fs::write(parent.join("taken/notes.txt"), "mine").unwrap();
    let error = run::create(&parent, "taken").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(parent.join("taken/notes.txt")).unwrap(), "mine");
    assert_eq!(fs::read_dir(parent.join("taken")).unwrap().count(), 1);
}

#[test]
fn a_new_app_bundles_cleanly_with_its_pages_on_the_hashed_assets() {
    let parent = folder("new-bundles");
    let app = run::create(&parent, "shop").unwrap();
    for (path, _) in template::files("shop").unwrap() {
        assert!(app.join(path).is_file(), "{path} was not written");
    }
    let bundled = run::bundle(&app, None).unwrap();
    assert_eq!(bundled.out, fs::canonicalize(app.join(args::DEFAULT_OUT)).unwrap());
    assert_eq!(bundled.pages, ["index.html"]);
    let html = fs::read_to_string(bundled.out.join("index.html")).unwrap();
    for name in ["style.css", "app.js", "label.js"] {
        let hashed = bundled.manifest.get(name).unwrap();
        assert_ne!(hashed, name);
        assert!(bundled.out.join("assets").join(hashed).is_file(), "{hashed} is missing");
        if name != "label.js" {
            assert!(html.contains(&format!("\"assets/{hashed}\"")), "{name} is not pointed at {hashed}:\n{html}");
        }
        assert!(!html.contains(&format!("\"assets/{name}\"")), "{name} is still named as it was");
    }
    // The style sheet is minified, and reads the same.
    let source = fs::read_to_string(app.join("assets/style.css")).unwrap();
    let sheet = fs::read_to_string(bundled.out.join("assets").join(bundled.manifest.get("style.css").unwrap())).unwrap();
    assert!(sheet.len() < source.len() && !sheet.contains('\n'), "not minified:\n{sheet}");
    assert_eq!(assets::css::minify(source.as_bytes()).as_deref(), Some(sheet.as_bytes()));
    // So are the scripts.
    for name in ["app.js", "label.js"] {
        let source = fs::read(app.join("assets").join(name)).unwrap();
        let script = fs::read(bundled.out.join("assets").join(bundled.manifest.get(name).unwrap())).unwrap();
        assert_eq!(assets::js::minify(&source).as_deref(), Some(script.as_slice()), "{name} is not minified");
        assert!(script.len() < source.len(), "{name} is no smaller");
    }
    // label.js is only imported by app.js: the import map sends it on.
    let map = html.find("<script type=\"importmap\">").expect("no import map");
    assert!(html[map..].contains(&format!("\"/assets/label.js\":\"/assets/{}\"", bundled.manifest.get("label.js").unwrap())));
    assert!(map < html.find("<script type=\"module\"").unwrap());
    assert!(!bundled.out.join("index.html.partial").exists());
    // A second bundle of the same app gives the same page.
    run::bundle(&app, None).unwrap();
    assert_eq!(fs::read_to_string(bundled.out.join("index.html")).unwrap(), html);
}

/// A connection whose request is `input` and whose response goes to `output`.
struct Duplex {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Read for Duplex {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Duplex {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn get(router: &http::router::Router<server::Handler>, path: &str) -> String {
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    let mut stream = Duplex { input: Cursor::new(request.into_bytes()), output: Vec::new() };
    server::handle(&mut stream, router).unwrap();
    String::from_utf8_lossy(&stream.output).into_owned()
}

#[test]
fn serve_answers_a_folder_with_its_index_and_leaves_the_rest_to_files() {
    let dir = folder("serve");
    fs::write(dir.join("index.html"), "top page").unwrap();
    fs::create_dir(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/index.html"), "docs page").unwrap();
    fs::create_dir(dir.join("empty")).unwrap();
    fs::write(dir.join(".secret"), "hidden").unwrap();
    let router = run::router(&dir).unwrap();
    let top = get(&router, "/");
    let tag = watch::script_tag(&watch::mark(&run::snapshot(&dir)));
    assert!(top.starts_with("HTTP/1.1 200") && top.ends_with(&format!("top page{tag}")), "{top}");
    let docs = get(&router, "/docs/");
    assert!(docs.starts_with("HTTP/1.1 200") && docs.ends_with(&format!("docs page{tag}")), "{docs}");
    assert!(get(&router, "/docs/index.html").ends_with(&format!("docs page{tag}")));
    for missing in ["/empty/", "/docs", "/nothing.html", "/.secret", "/../index.html", "/%2e%2e/"] {
        let answer = get(&router, missing);
        assert!(answer.starts_with("HTTP/1.1 404") || answer.starts_with("HTTP/1.1 400"), "{missing}: {answer}");
    }
    assert_eq!(page::with_index("/a/"), Some("/a/index.html".into()));
    assert_eq!(page::with_index("/a"), None);
}

fn hashes(name: &str) -> Option<String> {
    match name {
        "app.js" => Some("app.111.js".into()),
        "style.css" => Some("style.222.css".into()),
        "img/logo.png" => Some("img/logo.333.png".into()),
        _ => None,
    }
}

#[test]
fn only_the_src_and_href_that_name_an_asset_are_rewritten() {
    let html = concat!(
        "<link rel=stylesheet HREF=\"assets/style.css\">",
        "<img src='/assets/img/logo.png?v=1' alt=\"assets/app.js\" data-src=\"assets/app.js\">",
        "<a href=./assets/style.css#top>x</a>",
        "<a href=\"assetsx/app.js\">y</a><a href=\"other/assets/app.js\">z</a>",
        "<a href=\"https://example.com/assets/app.js\">w</a>",
        "<p>see assets/app.js or src=\"assets/app.js\" here</p>",
    );
    let out = page::rewrite(html, hashes, None).unwrap();
    assert_eq!(
        out,
        concat!(
            "<link rel=stylesheet HREF=\"assets/style.222.css\">",
            "<img src='/assets/img/logo.333.png?v=1' alt=\"assets/app.js\" data-src=\"assets/app.js\">",
            "<a href=./assets/style.222.css#top>x</a>",
            "<a href=\"assetsx/app.js\">y</a><a href=\"other/assets/app.js\">z</a>",
            "<a href=\"https://example.com/assets/app.js\">w</a>",
            "<p>see assets/app.js or src=\"assets/app.js\" here</p>",
        )
    );
}

#[test]
fn a_page_that_names_a_missing_asset_is_an_error() {
    let error = page::rewrite("<script src=\"assets/gone.js\"></script>", hashes, None).unwrap_err();
    assert!(error.contains("assets/gone.js"), "{error}");
    assert!(page::rewrite("<img src=/assets/gone.png>", hashes, None).is_err());
    assert!(page::rewrite("<a href=\"assets/\">folder</a>", hashes, None).is_ok());
}

#[test]
fn comments_declarations_and_script_text_are_left_alone() {
    let html = concat!(
        "<!DOCTYPE html><!-- <img src=\"assets/gone.png\"> -->",
        "<script>if (a < b) { x = '<img src=\"assets/gone.png\">'; }</script>",
        "<STYLE>p::before { content: \"<a href='assets/gone.css'>\" }</style>",
        "<script src=\"assets/app.js\"></script>",
    );
    let out = page::rewrite(html, hashes, None).unwrap();
    assert!(out.ends_with("<script src=\"assets/app.111.js\"></script>"), "{out}");
    assert!(out.contains("<!-- <img src=\"assets/gone.png\"> -->"));
    assert!(out.contains("'<img src=\"assets/gone.png\">'"));

    // Only a delimited end tag ends the text: `</scripture>` does not.
    let script = "<script>const x = '</scripture><img src=\"assets/gone.png\">';</script>";
    assert_eq!(page::rewrite(script, hashes, None).unwrap(), script);

    let style = "<style>p::before { content: '</styleguide><a href=\"assets/gone.css\">'; }</style>";
    assert_eq!(page::rewrite(style, hashes, None).unwrap(), style);

    for end in ["</script>", "</script >", "</script/>", "</ScRiPt>"] {
        let html = format!("<script>1</scripture><img src=\"assets/gone.png\">;2{end}<img src=\"assets/app.js\">");
        let expected = format!("<script>1</scripture><img src=\"assets/gone.png\">;2{end}<img src=\"assets/app.111.js\">");
        assert_eq!(page::rewrite(&html, hashes, None).unwrap(), expected, "{end}");
    }
}

#[test]
fn the_import_map_goes_once_before_the_first_script() {
    let map = "{\"imports\":{}}";
    let html = "<head><title>t</title><Script type=module src=\"assets/app.js\"></script><script>1</script></head>";
    let out = page::rewrite(html, hashes, Some(map)).unwrap();
    assert_eq!(
        out,
        "<head><title>t</title><script type=\"importmap\">{\"imports\":{}}</script>\n<Script type=module src=\"assets/app.111.js\"></script><script>1</script></head>"
    );
    assert_eq!(page::rewrite("<p>no scripts</p>", hashes, Some(map)).unwrap(), "<p>no scripts</p>");
    assert_eq!(page::rewrite("<!-- <script> --><p>x</p>", hashes, Some(map)).unwrap(), "<!-- <script> --><p>x</p>");
}

#[test]
fn bundle_refuses_the_apps_own_folder_and_writes_no_page_when_one_is_broken() {
    let parent = folder("bundle-refuses");
    let app = run::create(&parent, "site").unwrap();
    assert!(run::bundle(&app, Some(&app)).is_err());
    assert!(run::bundle(&app, Some(&parent)).is_err());
    assert_eq!(fs::read_to_string(app.join("README.md")).unwrap(), template::files("site").unwrap()[4].1);
    // It sorts after index.html, so index.html is ready before it fails.
    // Not UTF-8, so it cannot be read as a page.
    fs::write(app.join("zz.html"), b"<p>\xff</p>").unwrap();
    let out = parent.join("out");
    let error = run::bundle(&app, Some(&out)).unwrap_err();
    assert!(error.contains("zz.html"), "{error}");
    assert!(!out.join("index.html").exists(), "a page was written though another is broken");
    assert!(!out.join("zz.html").exists());
}

fn stamps(pairs: &[(&str, u64)]) -> watch::Snapshot {
    pairs.iter().map(|(name, n)| (name.to_string(), (*n, 0))).collect()
}

#[test]
fn a_change_is_a_style_swap_a_page_patch_or_a_reload() {
    use watch::Change::*;
    let old = stamps(&[("index.html", 1), ("assets/style.css", 1), ("assets/app.js", 1)]);
    assert!(watch::changes(&old, &old).is_empty());
    let style = stamps(&[("index.html", 1), ("assets/style.css", 2), ("assets/app.js", 1)]);
    assert_eq!(watch::changes(&old, &style), vec![Style("assets/style.css".into())]);
    let page = stamps(&[("index.html", 2), ("assets/style.css", 1), ("assets/app.js", 1)]);
    assert_eq!(watch::changes(&old, &page), vec![Markup("index.html".into())]);
    let script = stamps(&[("index.html", 2), ("assets/style.css", 1), ("assets/app.js", 2)]);
    assert_eq!(watch::changes(&old, &script), vec![Reload]);
    let added = stamps(&[("index.html", 1), ("assets/style.css", 1), ("assets/app.js", 1), ("new.css", 1)]);
    assert_eq!(watch::changes(&old, &added), vec![Reload]);
    let gone = stamps(&[("index.html", 1), ("assets/style.css", 1)]);
    assert_eq!(watch::changes(&old, &gone), vec![Reload]);
    assert_eq!(watch::events(&[Style("a.css".into()), Markup("b.html".into())]), "event: style\ndata: a.css\n\nevent: markup\ndata: b.html\n\n");
    assert_eq!(watch::events(&[Style("a\nb.css".into())]), "event: reload\ndata: \n\n");
    assert_eq!(watch::events(&[]), "");
}

#[test]
fn the_reload_script_goes_before_the_last_body_end() {
    let tag = "<script src=\"/__app/reload.js\" data-seen=\"12ab\"></script>";
    assert_eq!(watch::inject("<body>a</body><!--</BODY>--></BODY>", "12ab"), format!("<body>a</body><!--</BODY>-->{tag}</BODY>"));
    assert_eq!(watch::inject("bare", "12ab"), format!("bare{tag}"));
}

#[test]
fn serve_streams_each_change_and_never_watches_dot_files_or_dist() {
    let dir = folder("watch");
    fs::create_dir_all(dir.join("assets")).unwrap();
    fs::create_dir_all(dir.join("dist")).unwrap();
    fs::write(dir.join("assets/style.css"), "a{}").unwrap();
    fs::write(dir.join("index.html"), "x").unwrap();
    let shot = run::snapshot(&dir);
    assert_eq!(shot.keys().cloned().collect::<Vec<_>>(), ["assets/style.css", "index.html"]);
    let stream = run::changes(dir.clone(), std::time::Duration::from_millis(20), None);
    assert!(stream.headers().iter().any(|(n, v)| n == "Content-Type" && v == "text/event-stream"));
    assert_eq!(stream.next_piece().unwrap().unwrap(), b": watching\n\n");
    fs::write(dir.join("dist/x.css"), "ignored").unwrap();
    fs::write(dir.join(".hidden"), "ignored").unwrap();
    fs::write(dir.join("assets/style.css"), "a{color:red}").unwrap();
    assert_eq!(stream.next_piece().unwrap().unwrap(), b"event: style\ndata: assets/style.css\n\n");
    fs::write(dir.join("index.html"), "yy").unwrap();
    assert_eq!(stream.next_piece().unwrap().unwrap(), b"event: markup\ndata: index.html\n\n");
    let router = run::router(&dir).unwrap();
    let js = get(&router, "/__app/reload.js");
    assert!(js.starts_with("HTTP/1.1 200") && js.ends_with(watch::RELOAD_JS), "{js}");
    let page = get(&router, "/");
    assert!(page.contains("no-store") && !page.to_ascii_lowercase().contains("etag"), "{page}");
}

/// An edit can land after the page was read and before its script asks for the changes.
#[test]
fn an_edit_before_the_page_asks_for_changes_reloads_it() {
    let dir = folder("early-edit");
    fs::write(dir.join("index.html"), "old").unwrap();
    let router = run::router(&dir).unwrap();
    let page = get(&router, "/");
    let mark = page.split("data-seen=\"").nth(1).unwrap().split('"').next().unwrap();
    let first = |mark: &str| {
        let head = format!("GET /__app/changes?seen={mark} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let Ok(Parsed::Done(request, _)) = parse(head.as_bytes()) else { panic!("not a request") };
        let Found::Route(handler, params) = router.find("GET", &request.path) else { panic!("no such route") };
        let stream = handler(&server::Call { request: &request, params, body: b"", peer: None });
        String::from_utf8(stream.next_piece().unwrap().unwrap()).unwrap()
    };
    assert_eq!(first(mark), ": watching\n\n");
    fs::write(dir.join("index.html"), "edited").unwrap();
    assert_eq!(first(mark), "event: reload\ndata: \n\n");
}

#[test]
fn a_package_command_names_one_program() {
    let plain = Command::Package { program: "shop".into(), config: "app.json".into(), out: "dist".into(), sign: None, dmg: false };
    assert_eq!(parsed("package shop"), Ok(plain));
    let full = Command::Package { program: "shop".into(), config: "a.json".into(), out: "o".into(), sign: Some("Me".into()), dmg: true };
    assert_eq!(parsed("package --dmg --config a.json shop --sign Me --out o"), Ok(full));
    for refused in ["package", "package --dmg", "package a b", "package a --dmg --dmg", "package a --sign", "package a --out x --out y",
                    "package a --icon i.png", "package a --config"] {
        assert!(parsed(refused).is_err(), "{refused:?} was taken");
    }
}

/// A square PNG's first 24 bytes and something after them.
fn png(width: u32, height: u32) -> Vec<u8> {
    [&b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..], &width.to_be_bytes(), &height.to_be_bytes(), b"rest"].concat()
}

const SHOP: &str = r#"{"name": "Shop & <Co>", "id": "com.example.shop", "version": "1.4.2"}"#;

#[test]
fn an_apps_settings_are_taken_whole_or_refused_with_the_key_at_fault() {
    let config = package::config(SHOP).unwrap();
    assert_eq!((config.name.as_str(), config.id.as_str(), config.version.as_str()), ("Shop & <Co>", "com.example.shop", "1.4.2"));
    assert_eq!((config.icon, config.resources, config.macos, config.copyright), (None, None, None, None));
    assert_eq!((config.maintainer, config.description, config.depends, config.camera, config.microphone), (None, None, None, None, None));
    let with = |key: &str, value: &str| {
        let mut fields = vec![("name", "Shop"), ("id", "com.example.shop"), ("version", "1.0")];
        fields.retain(|(k, _)| *k != key);
        fields.push((key, value));
        let fields = fields.iter().map(|(k, v)| (k.to_string(), json::Value::String(v.to_string()))).collect();
        package::config(&json::encode(&json::Value::Object(fields)))
    };
    let long = "é".repeat(package::MAX_NAME);
    for (key, good) in [("name", "Shop"), ("name", "Tea & co."), ("name", &long), ("id", "a.b"), ("id", "com.Ex-1.shop2"),
                        ("version", "0"), ("version", "10.0.9999"), ("macos", "13.3"), ("copyright", "© 2026 A <b>"), ("maintainer", "Tea é Co. <a.b+c@example.com>"),
                        ("description", "Sells tea: 3 \\ cup"), ("camera", "To scan a <code>"), ("microphone", "Pour parler à l'équipe"), ("depends", "libc6"), ("depends", "libc6 (>= 2.34), libssl3|libssl1.1 (<< 1:2~rc1)")] {
        let good = good.trim_end_matches('.');
        assert!(with(key, good).is_ok(), "{key} {good:?} was refused");
    }
    let longer = "a".repeat(package::MAX_NAME + 1);
    for (key, bad) in [("name", ""), ("name", ".Shop"), ("name", "Shop."), ("name", " Shop"), ("name", "a/b"), ("name", "a:b"), ("name", "a\nb"),
                       ("name", ".."), ("name", &longer), ("id", "shop"), ("id", ""), ("id", "com..shop"), ("id", "com.shop."), ("id", "com.my_shop"),
                       ("id", "com.é"), ("version", ""), ("version", "1.2.3.4"), ("version", "1."), ("version", "v1"), ("version", "01"),
                       ("version", "1-beta"), ("macos", "11.x"), ("copyright", "a\0"), ("nmae", "Shop"),
                       ("maintainer", ""), ("maintainer", "Shop"), ("maintainer", "<a@b>"), ("maintainer", "A <a>"), ("maintainer", "A <a@b> c"),
                       ("maintainer", "A <a@b>, B <a@b>"), ("maintainer", "A\nDepends: x <a@b>"), ("maintainer", "A <a@b@c>"), ("maintainer", "A <a @b>"),
                       ("camera", ""), ("camera", " "), ("camera", "a\nb"), ("microphone", ""), ("microphone", "a\0"),
                       ("description", ""), ("description", " a"), ("description", "a\nPriority: required"),
                       ("depends", ""), ("depends", "libc6,"), ("depends", "Libc6"), ("depends", "libc6 (2.34)"), ("depends", "libc6 (>= 2.34"),
                       ("depends", "libc6 (~> 2)"), ("depends", "a b"), ("depends", "a\nEssential: yes")] {
        let error = with(key, bad).expect_err(&format!("{key} {bad:?} was taken"));
        assert!(error.contains(key), "{key} {bad:?}: {error}");
    }
    for (text, fault) in [(r#"{"name": "Shop", "version": "1.0"}"#, "id: missing"), ("[]", "object"), ("{", "not JSON"),
                          (r#"{"name": "Shop", "id": "a.b", "version": 1.0}"#, "version: not a string")] {
        let error = package::config(text).expect_err(text);
        assert!(error.contains(fault), "{text}: {error}");
    }
}

#[test]
fn the_property_list_names_the_program_and_escapes_what_it_is_given() {
    let mut config = package::config(SHOP).unwrap();
    let plain = package::info_plist(&config, "shop");
    let has = |plist: &str, key: &str, value: &str| plist.contains(&format!("<key>{key}</key>\n  <string>{value}</string>\n"));
    assert!(has(&plain, "CFBundleName", "Shop &amp; &lt;Co&gt;"), "{plain}");
    assert!(has(&plain, "CFBundleExecutable", "shop") && has(&plain, "CFBundleShortVersionString", "1.4.2"), "{plain}");
    assert!(has(&plain, "LSMinimumSystemVersion", "11.0") && plain.contains("<key>NSHighResolutionCapable</key>\n  <true/>"), "{plain}");
    assert!(!plain.contains("CFBundleIconFile") && !plain.contains("Copyright"), "{plain}");
    assert_eq!(package::plist_id(&plain), Some("com.example.shop"));
    (config.icon, config.macos, config.copyright) = (Some("i.png".into()), Some("13.3".into()), Some("© A".into()));
    let full = package::info_plist(&config, "shop");
    assert!(has(&full, "CFBundleIconFile", "AppIcon.icns") && has(&full, "LSMinimumSystemVersion", "13.3") && has(&full, "NSHumanReadableCopyright", "© A"), "{full}");
}

#[test]
fn a_declared_permission_is_in_the_property_list_and_the_entitlements() {
    let mut config = package::config(SHOP).unwrap();
    assert!(!package::info_plist(&config, "shop").contains("UsageDescription"));
    assert_eq!(package::entitlements(&config), None);
    config.camera = Some("To scan a <code>".into());
    let plist = package::info_plist(&config, "shop");
    assert!(plist.contains("<key>NSCameraUsageDescription</key>\n  <string>To scan a &lt;code&gt;</string>\n"), "{plist}");
    assert!(!plist.contains("NSMicrophone"), "{plist}");
    let entitlements = package::entitlements(&config).unwrap();
    assert!(entitlements.contains("<key>com.apple.security.device.camera</key>\n  <true/>\n"), "{entitlements}");
    assert!(entitlements.ends_with("</dict>\n</plist>\n") && !entitlements.contains("audio-input"), "{entitlements}");
    config.microphone = Some("To talk".into());
    let plist = package::info_plist(&config, "shop");
    assert!(plist.contains("<key>NSMicrophoneUsageDescription</key>\n  <string>To talk</string>\n"), "{plist}");
    assert!(package::entitlements(&config).unwrap().contains("<key>com.apple.security.device.audio-input</key>\n  <true/>\n"));
}

#[test]
fn an_icon_is_one_png_of_a_size_macos_knows() {
    for (side, kind) in [(128, b"ic07"), (256, b"ic08"), (512, b"ic09"), (1024, b"ic10")] {
        let png = png(side, side);
        let icon = package::icns(&png).unwrap();
        let length = |at: usize| u32::from_be_bytes(icon[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((&icon[..4], length(4)), (&b"icns"[..], icon.len()));
        assert_eq!((&icon[8..12], length(12)), (&kind[..], icon.len() - 8));
        assert_eq!(icon[16..], png);
    }
    assert!(package::icns(&png(512, 256)).unwrap_err().contains("512 by 256"));
    assert!(package::icns(&png(64, 64)).is_err());
    assert!(package::icns(&png(512, 512)[..23]).is_err());
    assert!(package::icns(b"GIF89a, and more than twenty-four bytes").is_err());
}

/// This test program, as the program to package: signing needs a real one.
fn program() -> PathBuf {
    std::env::current_exe().unwrap()
}

/// A folder with `app.json`, an icon and resources.
fn settings(name: &str) -> PathBuf {
    let dir = folder(name);
    fs::write(dir.join("app.json"), r#"{"name": "My Shop", "id": "com.example.shop", "version": "1.0", "icon": "i.png", "resources": "files"}"#).unwrap();
    fs::write(dir.join("i.png"), png(512, 512)).unwrap();
    fs::create_dir_all(dir.join("files/deep")).unwrap();
    fs::write(dir.join("files/deep/prices.txt"), "tea 3").unwrap();
    fs::write(dir.join("files/.DS_Store"), "x").unwrap();
    dir
}

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn a_packaged_app_has_the_program_its_icon_and_its_files() {
    let dir = settings("package-app");
    let ask = run::Package { program: &program(), config: &dir.join("app.json"), out: &dir.join("out"), sign: None, dmg: false };
    let packaged = run::package(&ask).unwrap();
    let app = dir.join("out/My Shop.app");
    assert_eq!(packaged, run::Packaged { app: app.clone(), dmg: None, signed: cfg!(target_os = "macos") });
    assert_eq!(names(&dir.join("out")), ["My Shop.app"], "something was left beside the app");
    assert_eq!(names(&app.join("Contents/Resources")), ["AppIcon.icns", "deep"]);
    assert_eq!(fs::read_to_string(app.join("Contents/Resources/deep/prices.txt")).unwrap(), "tea 3");
    let inside = app.join("Contents/MacOS").join(program().file_name().unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&inside).unwrap().permissions().mode() & 0o777, 0o755);
        // (A test beside this one that starts a program just now holds the copy open for writing until that program runs,
        // and Linux doesn't start a file that is open for writing.)
        let start = || match std::process::Command::new(&inside).arg("--list").output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(10));
                None
            }
            ran => Some(ran.unwrap()),
        };
        let ran = (0..500).find_map(|_| start()).expect("the copy stays open for writing");
        assert!(ran.status.success(), "the packaged program does not start");
    }
    let plist = fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
    assert!(plist.contains(&format!("<string>{}</string>", inside.file_name().unwrap().to_str().unwrap())));
}

#[test]
fn packaging_again_replaces_only_the_same_app_and_a_failure_leaves_it() {
    let dir = settings("package-again");
    let (config, out, program) = (dir.join("app.json"), dir.join("out"), program());
    let ask = run::Package { program: &program, config: &config, out: &out, sign: None, dmg: false };
    let app = run::package(&ask).unwrap().app;
    fs::remove_file(dir.join("files/deep/prices.txt")).unwrap();
    fs::write(dir.join("files/new.txt"), "").unwrap();
    run::package(&ask).unwrap();
    assert_eq!(names(&app.join("Contents/Resources")), ["AppIcon.icns", "deep", "new.txt"]);
    assert_eq!(names(&app.join("Contents/Resources/deep")), [""; 0], "a file of the earlier app is still there");

    fs::write(dir.join("i.png"), "no picture").unwrap();
    assert!(run::package(&ask).unwrap_err().contains("i.png"));
    assert_eq!(names(&app.join("Contents/Resources")), ["AppIcon.icns", "deep", "new.txt"]);
    assert_eq!(names(&out), ["My Shop.app"], "a failure left its work behind");

    fs::write(dir.join("i.png"), png(512, 512)).unwrap();
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, text.replace("com.example.shop", "com.example.other")).unwrap();
    assert!(run::package(&ask).unwrap_err().contains("move it away first"));
    assert_eq!(names(&app.join("Contents/Resources")), ["AppIcon.icns", "deep", "new.txt"]);
}

#[test]
fn an_app_is_never_copied_into_itself_or_given_a_link() {
    let dir = settings("package-links");
    let config = dir.join("app.json");
    let ask = run::Package { program: &program(), config: &config, out: &dir.join("files/out"), sign: None, dmg: false };
    assert!(run::package(&ask).unwrap_err().contains("into itself"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/hosts", dir.join("files/hosts")).unwrap();
        let ask = run::Package { out: &dir.join("out"), ..ask };
        assert!(run::package(&ask).unwrap_err().contains("only files and folders"));
        assert_eq!(names(&dir.join("out")), [""; 0]);
    }
}

#[test]
fn signing_and_disk_images_are_refused_away_from_macos() {
    assert!(package::tools_here(false, true).unwrap_err().contains("need macOS"));
    for (mac, asked) in [(false, false), (true, false), (true, true)] {
        assert_eq!(package::tools_here(mac, asked), Ok(()));
    }
}

#[test]
fn the_completions_offer_just_what_the_command_line_takes() {
    let told: Vec<&str> = args::USAGE.lines().map(|line| line.split("app ").nth(1).unwrap()).collect();
    let mut names: Vec<&str> = told.iter().map(|usage| usage.split(' ').next().unwrap()).collect();
    names.dedup();
    assert_eq!(names, complete::COMMANDS.iter().map(|command| command.name).collect::<Vec<_>>());
    for command in complete::COMMANDS {
        // A command has a line of usage for each way to call it.
        let mut offered = BTreeSet::new();
        for usage in told.iter().filter(|usage| usage.split(' ').next() == Some(command.name)) {
            let mut line = command.name.to_string();
            line.push_str(match command.takes {
                complete::Value::Nothing => "",
                complete::Value::Shell => " bash",
                _ => " shop",
            });
            let mut here = 0;
            for (option, value, about) in command.options.iter().filter(|(option, _, _)| usage.contains(option)) {
                here += 1;
                assert!(!about.contains(['\'', '"', ':', '[', ']']), "{about}");
                offered.insert(*option);
                // "--deb|--rpm" takes one of the two.
                if usage.contains(&format!("|{option}")) {
                    let other = format!("{} shop {option}", command.name);
                    assert!(parsed(&other).is_ok(), "{other:?} was refused");
                    continue;
                }
                // A flag stands alone; the others take a value.
                line.push_str(&format!(" {option}"));
                if *value != complete::Value::Nothing {
                    line.push_str(" 80");
                }
            }
            assert_eq!(usage.matches("--").count(), here, "{usage}");
            assert!(parsed(&line).is_ok(), "{line:?} was refused");
        }
        assert_eq!(offered.len(), command.options.len(), "{} has an option its usage lacks", command.name);
        assert!(!command.about.contains(['\'', '"', ':', '[', ']']), "{}", command.about);
        for &(_, shell) in complete::SHELLS {
            let script = complete::script(shell);
            assert!(script.contains(command.name), "{shell:?} lacks {}", command.name);
            for (option, _, _) in command.options {
                assert!(script.contains(option.trim_start_matches('-')), "{shell:?} lacks {option}");
            }
        }
    }
}

/// What a shell prints for `script`, run in `dir`.
fn shell_says(shell: &str, options: &[&str], script: &str, dir: &PathBuf) -> String {
    let mut run = std::process::Command::new(shell);
    let out = run.args(options).arg("-c").arg(script).current_dir(dir).output().unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{shell}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[cfg_attr(windows, ignore = "the bash there may be another system's")]
fn bash_completes_commands_options_folders_and_shells() {
    let dir = folder("bash");
    fs::create_dir(dir.join("shop")).unwrap();
    fs::create_dir(dir.join("show room")).unwrap();
    fs::write(dir.join("shot.txt"), "").unwrap();
    // The words of the line, the last of which is being typed, and what is offered.
    for (words, offered) in [
        ("''", "new|serve|bundle|package|completions|doctor|help|"),
        ("se", "serve|"),
        ("x", ""),
        ("new sh", ""),
        ("serve sh", "shop|show room|"),
        ("serve -", "--port|"),
        ("serve --port ''", ""),
        ("serve --port sh", ""),
        ("serve --port 80 shop", "shop|"),
        ("bundle shop --", "--out|"),
        ("bundle --out show", "show room|"),
        ("package sh", "shop|show room|shot.txt|"),
        ("package shop --", "--config|--out|--sign|--dmg|--deb|--rpm|--msi|"),
        ("package shop --dmg --", "--config|--out|--sign|--dmg|--deb|--rpm|--msi|"),
        ("package --dmg sho", "shop|show room|shot.txt|"),
        ("package shop --config shot", "shot.txt|"),
        ("package shop --out show", "show room|"),
        ("package shop --sign sh", ""),
        ("package shop --dmg ''", "shop|show room|shot.txt|"),
        ("completions ''", "bash|zsh|fish|"),
        ("completions z", "zsh|"),
        ("doctor ''", ""),
        ("help ''", ""),
    ] {
        // Outside a completion compopt fails, as it does in the bash that lacks it.
        for (compopt, offered) in [("compopt() { :; }", offered.to_string()), ("", offered.replace("w r", "w\\ r"))] {
            let script = format!(
                "{}\n{compopt}\nCOMP_WORDS=(app {words}); COMP_CWORD=$((${{#COMP_WORDS[@]}} - 1)); _app; for it in \"${{COMPREPLY[@]}}\"; do printf '%s|' \"$it\"; done",
                complete::script(complete::Shell::Bash),
            );
            // (folders come in the order of the disk)
            let sorted = |text: &str| text.split_terminator('|').map(String::from).collect::<BTreeSet<_>>();
            assert_eq!(sorted(&shell_says("bash", &["--norc"], &script, &dir)), sorted(&offered), "app {words}");
        }
    }
    fs::remove_dir_all(&dir).unwrap();
}

/// Only what the script asks of zsh's own functions, as they need a terminal.
#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "only macOS is sure to have zsh")]
fn zsh_is_asked_for_the_right_words() {
    let dir = folder("zsh");
    let start = "compdef() { print -r -- compdef $@; }; _describe() { print -r -- $1 ${(P)#2}; }; _arguments() { print -rl -- $words[1] $CURRENT $@; }\n";
    for (words, asked) in [
        ("''", "command 7\n"),
        ("new ''", "new\n2\n1:name: \n"),
        ("serve ''", "serve\n2\n--port[the port to listen on]:port: \n1:folder:_files -/\n"),
        ("bundle --out ''", "bundle\n3\n--out[the folder to write]:folder:_files -/\n1:folder:_files -/\n"),
        ("package ''", "package\n2\n--config[the settings file]:file:_files\n--out[the folder to write]:folder:_files -/\n--sign[the identity to sign with]:identity: \n--dmg[also write a disk image]\n--deb[make a package for Debian and Ubuntu instead]\n--rpm[make a package for Fedora and openSUSE instead]\n--msi[make a package for Windows instead]\n1:file:_files\n"),
        ("package --dmg ''", "package\n3\n--config[the settings file]:file:_files\n--out[the folder to write]:folder:_files -/\n--sign[the identity to sign with]:identity: \n--dmg[also write a disk image]\n--deb[make a package for Debian and Ubuntu instead]\n--rpm[make a package for Fedora and openSUSE instead]\n--msi[make a package for Windows instead]\n1:file:_files\n"),
        ("completions ''", "completions\n2\n1:shell:(bash zsh fish)\n"),
        ("doctor ''", ""),
        ("help ''", ""),
    ] {
        let script = format!("{start}{}\nwords=(app {words}); CURRENT=${{#words}}; _app", complete::script(complete::Shell::Zsh));
        assert_eq!(shell_says("zsh", &["-f"], &script, &dir), format!("compdef _app app\n{asked}"), "app {words}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

/// What fish offers for each line, as it prints it: one word to a line, then a tab and what it is for.
#[test]
#[ignore = "needs fish, which not every system has: run with --ignored"]
fn fish_offers_commands_options_folders_and_shells() {
    let dir = folder("fish");
    fs::create_dir(dir.join("shop")).unwrap();
    fs::create_dir(dir.join("show room")).unwrap();
    fs::write(dir.join("shot.txt"), "").unwrap();
    for (line, offered) in [
        ("", "new|serve|bundle|package|completions|doctor|help"),
        ("se", "serve"),
        ("x", ""),
        ("serve --", "--port"),
        ("bundle --", "--out"),
        ("bundle sh", "shop/|show room/"),
        ("package --", "--config|--out|--sign|--dmg|--deb|--rpm|--msi"),
        ("package shop --dmg --", "--config|--out|--sign|--dmg|--deb|--rpm|--msi"),
        ("package sh", "shop/|show room/|shot.txt"),
        ("completions ", "bash|zsh|fish"),
        ("completions z", "zsh"),
        ("help ", ""),
    ] {
        let script = format!("{}\ncomplete -C 'app {line}'", complete::script(complete::Shell::Fish));
        let said = shell_says("fish", &["--no-config"], &script, &dir);
        let words: BTreeSet<&str> = said.lines().map(|row| row.split('\t').next().unwrap()).collect();
        let wanted: BTreeSet<&str> = offered.split('|').filter(|word| !word.is_empty()).collect();
        assert_eq!(words, wanted, "app {line}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

/// A machine with everything, but for what `differs` answers.
fn machine(system: System, chrome: Option<&str>, differs: impl Fn(&Ask) -> Option<Answer>) -> Vec<doctor::Finding> {
    doctor::examine(system, chrome, &mut |ask| {
        differs(ask).unwrap_or_else(|| {
            Answer::Said(match ask.program {
                "rustc" if ask.source.is_empty() => "rustc 1.98.0 (88d9e12ae 2026-08-18)\n".into(),
                "rustc" => String::new(),
                "python3" => "Python 3.14.2\n".into(),
                _ => "Chromium 140.0.1\n".into(),
            })
        })
    })
}

fn finding<'a>(findings: &'a [doctor::Finding], name: &str) -> &'a doctor::Finding {
    findings.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no {name} in {findings:?}"))
}

fn is_missing(finding: &doctor::Finding) -> bool {
    matches!(&finding.state, State::Missing { fix } if !fix.is_empty())
}

#[test]
fn doctor_passes_a_machine_with_every_tool() {
    for system in [System::Mac, System::Windows, System::Other] {
        let findings = machine(system, None, |_| None);
        assert!(doctor::healthy(&findings), "{findings:?}");
        assert!(findings.iter().all(|f| f.state == State::Ready), "{findings:?}");
        assert_eq!(findings.iter().any(|f| f.name == "Chrome"), system != System::Windows);
    }
    let text = doctor::report(&machine(System::Mac, None, |_| None));
    assert!(text.starts_with("ok        rustc            rustc 1.98.0 (88d9e12ae 2026-08-18)\n"), "{text}");
    assert!(text.ends_with("This machine can build an app.\n"), "{text}");
}

#[test]
fn doctor_says_how_to_get_what_is_missing() {
    // No WebAssembly library: the error of the compiler, and the command that installs it.
    let findings = machine(System::Other, None, |ask| {
        ask.args.contains(&doctor::WASM).then(|| Answer::Failed("note: hm\nerror[E0463]: can't find crate for `std`\n  |\n".into()))
    });
    assert!(!doctor::healthy(&findings));
    assert_eq!(finding(&findings, "native programs").state, State::Ready);
    let wasm = finding(&findings, "WebAssembly");
    assert!(is_missing(wasm) && wasm.detail == "error[E0463]: can't find crate for `std`", "{wasm:?}");
    let text = doctor::report(&findings);
    assert!(text.contains("\nmissing   WebAssembly      error[E0463]") && text.contains("rustup target add wasm32-unknown-unknown"), "{text}");
    assert!(!text.contains("can build an app"), "{text}");

    // No linker: each system has its own way to get one.
    let fixes = [System::Mac, System::Windows, System::Other].map(|system| {
        let findings = machine(system, None, |ask| (ask.source.starts_with("fn main")).then(|| Answer::Failed("error: linker `cc` not found".into())));
        let linker = finding(&findings, "native programs");
        assert!(is_missing(linker) && !doctor::healthy(&findings));
        linker.state.clone()
    });
    assert!(fixes[0] != fixes[1] && fixes[1] != fixes[2] && fixes[0] != fixes[2]);

    // No rustc: what needs it is not tried, and not called missing.
    let findings = machine(System::Other, None, |ask| {
        assert!(ask.program != "rustc" || ask.source.is_empty(), "compiled without a compiler");
        (ask.program == "rustc").then_some(Answer::Absent)
    });
    assert!(is_missing(finding(&findings, "rustc")) && !doctor::healthy(&findings));
    assert_eq!(finding(&findings, "WebAssembly").state, State::Skipped);
    assert_eq!(finding(&findings, "native programs").state, State::Skipped);
}

#[test]
fn doctor_refuses_a_tool_that_is_too_old_or_has_no_version() {
    for (said, good) in [
        ("rustc 1.85.0 (4d91de4e4 2025-02-17)", true),
        ("rustc 1.84.1 (e71f9a9a9 2025-01-27)", false),
        ("rustc 1.100.0-nightly (abc 2026-12-01)", true),
        ("rustc 2.0.0", true),
        ("rustc 1.9.0", false),
        ("rustc", false),
        ("", false),
    ] {
        let findings = machine(System::Other, None, |ask| (ask.program == "rustc" && ask.source.is_empty()).then(|| Answer::Said(said.into())));
        assert_eq!(finding(&findings, "rustc").state == State::Ready, good, "{said:?}");
        assert_eq!(doctor::healthy(&findings), good, "{said:?}");
    }
    // On Windows `python3` may be a stand-in that only names a shop; `python` is the real one.
    let stand_in = |ask: &Ask| match ask.program {
        "python3" => Some(Answer::Failed("Python was not found".into())),
        "python" => Some(Answer::Said("Python 3.12.1".into())),
        _ => None,
    };
    assert_eq!(finding(&machine(System::Windows, None, stand_in), "Python").detail, "Python 3.12.1");
    let python = machine(System::Other, None, stand_in);
    assert!(is_missing(finding(&python, "Python")) && finding(&python, "Python").detail.contains("Python was not found"));
}

#[test]
fn doctor_can_do_without_chrome_and_takes_the_one_it_is_given() {
    let findings = machine(System::Mac, None, |ask| (!["rustc", "python3"].contains(&ask.program)).then_some(Answer::Absent));
    assert!(is_missing(finding(&findings, "Chrome")) && doctor::healthy(&findings));
    assert!(doctor::report(&findings).contains("\noptional  Chrome "));
    // CHROME that names nothing is not passed over for another, as in the tests.
    let findings = machine(System::Mac, Some("/no/chrome"), |ask| (ask.program == "/no/chrome").then_some(Answer::Absent));
    assert!(is_missing(finding(&findings, "Chrome")));
    let findings = machine(System::Mac, Some("/my/chrome"), |ask| (ask.program == "/my/chrome").then(|| Answer::Said("Mine 1.0\u{1b}[2J".into())));
    assert_eq!(finding(&findings, "Chrome").detail, "Mine 1.0[2J", "a control character went to the terminal");
}

/// This test was compiled here, so rustc is here and links programs.
#[cfg(panic = "unwind")]
#[test]
fn doctor_finds_the_compiler_that_built_this_test() {
    let findings = run::doctor().unwrap();
    assert_eq!(finding(&findings, "rustc").state, State::Ready, "{findings:?}");
    assert_eq!(finding(&findings, "native programs").state, State::Ready, "{findings:?}");
    let wasm = finding(&findings, "WebAssembly");
    assert!(wasm.state == State::Ready || wasm.detail.starts_with("error"), "{wasm:?}");
    // No other test calls run::doctor, so every folder of this process is from the call above.
    let ours = format!("app-doctor-{}-", std::process::id());
    let left: Vec<_> = std::fs::read_dir(std::env::temp_dir()).unwrap().map(|entry| entry.unwrap().file_name()).filter(|name| name.to_string_lossy().starts_with(&ours)).collect();
    assert!(left.is_empty(), "left its folder behind: {left:?}");
}
