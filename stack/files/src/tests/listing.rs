use super::{body, fetch, get, header, request, start, Dir, Files};
use crate::listing::{entry_name, MAX_ENTRIES};
use std::ffi::OsStr;
use std::fs;

#[test]
fn a_listing_is_opt_in_and_the_index_wins() {
    let dir = Dir::new();
    dir.write("site/folder/letter.txt", b"hello");
    let files = dir.site();
    assert_eq!(get(&files, "/folder/").status, 404);
    let files = files.list_directories(true);
    assert_eq!(get(&files, "/folder").status, 404);
    assert_eq!(get(&files, "/folder/index.html").status, 404);
    let response = get(&files, "/folder/");
    assert_eq!(response.status, 200);
    assert!(response.headers().iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type") && value == "text/html; charset=utf-8"
    }));
    assert!(String::from_utf8_lossy(&response.body).contains("href=\"/folder/letter.txt\""));
    let head = files.respond(&request("HEAD", "/folder/", &[]));
    assert_eq!(head.status, 200);
    assert!(!String::from_utf8_lossy(&head.to_head_bytes()).contains("<!doctype html>"));

    dir.write("site/folder/index.html", b"<p>index</p>");
    assert_eq!(body(&get(&files, "/folder/")), b"<p>index</p>");
}

#[test]
fn a_listing_encodes_links_and_escapes_labels_in_name_order() {
    let dir = Dir::new();
    let names = ["z.txt", "a%# &'b.txt", "b space.txt"];
    for name in names {
        dir.write(&format!("site/folder/{name}"), name.as_bytes());
    }
    let files = Files::new(dir.0.join("site"), "/static").unwrap().list_directories(true);
    let response = get(&files, "/static/folder%2f");
    assert_eq!(response.status, 200);
    let text = String::from_utf8(response.body.clone()).unwrap();
    let links: Vec<_> = text.lines().filter(|line| line.contains("<a ")).collect();
    assert_eq!(links, [
        "<li><a href=\"/static/folder/a%25%23%20%26%27b.txt\">a%# &amp;&#39;b.txt</a></li>",
        "<li><a href=\"/static/folder/b%20space.txt\">b space.txt</a></li>",
        "<li><a href=\"/static/folder/z.txt\">z.txt</a></li>",
    ]);
    assert_eq!(body(&get(&files, "/static/folder/a%25%23%20%26%27b.txt")), names[1].as_bytes());
    let root = get(&files, "/static");
    assert!(String::from_utf8_lossy(&root.body).contains("href=\"/static/folder/\""));

    let address = start(files);
    let (head, wire) = fetch(address, "GET", "/static/folder/", "");
    assert_eq!(header(&head, "Content-Type"), Some("text/html; charset=utf-8"));
    assert_eq!(wire, text.as_bytes());
    let (head_only, wire) = fetch(address, "HEAD", "/static/folder/", "");
    assert_eq!(header(&head_only, "Content-Length"), header(&head, "Content-Length"));
    assert!(wire.is_empty());
}

#[test]
fn a_listing_omits_hidden_and_unservable_names() {
    let dir = Dir::new();
    dir.write("site/.secret", b"secret");
    dir.write("site/okay.txt", b"visible");
    dir.write("site/.well-known/okay.txt", b"visible");
    #[cfg(unix)]
    for name in ["less<than", "double\"quote", "question?mark", "javascript:word"] {
        dir.write(&format!("site/{name}"), b"unservable");
    }
    let files = dir.site().list_directories(true);
    for files in [files.clone(), files.serve_dotfiles(true)] {
        let listing = get(&files, "/");
        let text = String::from_utf8(listing.body.clone()).unwrap();
        assert!(text.contains("href=\"/okay.txt\""));
        assert_eq!(get(&files, "/.well-known/").status, 404);
        for name in [".secret", ".well-known", "less", "double", "question", "javascript", "href=\"/.."] {
            assert!(!text.contains(name), "{name}");
        }
    }
    for name in ["..", "//word", "javascript:word", "less<than", "double\"quote", "question?mark"] {
        assert_eq!(entry_name(OsStr::new(name)), None, "{name}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(entry_name(OsStr::from_bytes(b"bad\xff.txt")), None);
    }
}

#[cfg(unix)]
#[test]
fn a_listing_uses_the_served_root_for_links() {
    use std::os::unix::fs::symlink;
    let dir = Dir::new();
    let outside = dir.write("outside.txt", b"outside");
    let hidden = dir.write("site/.secret", b"hidden");
    let inside = dir.write("site/file.txt", b"inside");
    symlink(outside, dir.0.join("site/outside-link")).unwrap();
    symlink(hidden, dir.0.join("site/hidden-link")).unwrap();
    symlink(inside, dir.0.join("site/inside-link")).unwrap();
    fs::create_dir(dir.0.join("site/hidden-index")).unwrap();
    symlink(dir.0.join("site/.secret"), dir.0.join("site/hidden-index/index.html")).unwrap();
    let files = dir.site().serve_dotfiles(true).list_directories(true);
    let listing = get(&files, "/");
    let text = String::from_utf8(listing.body.clone()).unwrap();
    assert!(text.contains("href=\"/inside-link\""));
    assert!(!text.contains("outside-link"));
    assert!(!text.contains("hidden-link"));
    assert!(!text.contains("hidden-index"));
    assert_eq!(body(&get(&files, "/hidden-index/")), b"hidden", "asked for by name, it is served as without a listing");
}

#[cfg(unix)]
#[test]
fn a_listing_leaves_out_folders_that_would_be_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new();
    dir.write("site/open/a.txt", b"a");
    dir.write("site/shut/a.txt", b"a");
    let index = dir.write("site/shut-index/index.html", b"index");
    let shut = dir.0.join("site/shut");
    let mode = |path: &std::path::Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    // It may be entered but not read, so its files are served and its names are not told.
    mode(&shut, 0o311);
    mode(&index, 0o000);
    if fs::read_dir(&shut).is_err() {
        let files = dir.site().list_directories(true);
        let text = String::from_utf8(get(&files, "/").body.clone()).unwrap();
        assert!(text.contains("href=\"/open/\""));
        assert!(!text.contains("shut"));
        assert_eq!(get(&files, "/shut/").status, 404);
        assert_eq!(get(&files, "/shut/a.txt").status, 200);
        assert_eq!(get(&files, "/shut-index/").status, 403);
    }
    mode(&shut, 0o755);
}

#[test]
fn a_folder_past_the_listing_limit_shows_a_message_instead_of_names() {
    let dir = Dir::new();
    let files = dir.site().list_directories(true);
    for i in 0..MAX_ENTRIES {
        dir.write(&format!("site/file{i:04}.txt"), b"x");
    }
    let full = get(&files, "/");
    assert_eq!(String::from_utf8(full.body.clone()).unwrap().matches("<a ").count(), MAX_ENTRIES);
    fs::write(dir.0.join("site/one-more.txt"), b"x").unwrap();
    let large = get(&files, "/");
    assert_eq!(large.status, 200);
    let text = String::from_utf8(large.body.clone()).unwrap();
    assert!(text.contains("This folder is too large to list."));
    assert!(!text.contains("<a "));
}
