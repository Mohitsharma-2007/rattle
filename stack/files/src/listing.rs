//! Names and HTML for the directory index. The caller checks which files
//! and folders are reachable before passing them here.

use std::ffi::OsStr;

pub(crate) const MAX_ENTRIES: usize = 1000;

/// `name` if a listing may show it: one that a request can name, and no
/// dotfile, `.well-known` included.
pub(crate) fn entry_name(name: &OsStr) -> Option<&str> {
    let name = name.to_str()?;
    (crate::path::allowed(name) && !name.contains('/') && !name.starts_with('.')).then_some(name)
}

/// Build a site-relative base, including the trailing slash. This also
/// works at the mount prefix itself and when a request writes a slash as %2F.
pub(crate) fn directory_url(prefix: &str, names: &[String]) -> String {
    let mut base = crate::location::location(prefix, None);
    for name in names {
        encode_name(&mut base, name);
        base.push('/');
    }
    base
}

pub(crate) fn page(base: &str, entries: Option<&[(String, bool)]>) -> Vec<u8> {
    let mut html = "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Directory listing</title>\n<h1>Directory listing</h1>\n".to_string();
    if let Some(entries) = entries {
        html.push_str("<ul>\n");
        for (name, folder) in entries {
            let mut href = base.to_string();
            encode_name(&mut href, name);
            let slash = if *folder { "/" } else { "" };
            href.push_str(slash);
            html.push_str("<li><a href=\"");
            escape_html(&mut html, &href);
            html.push_str("\">");
            escape_html(&mut html, name);
            html.push_str(slash);
            html.push_str("</a></li>\n");
        }
        html.push_str("</ul>\n");
    } else {
        html.push_str("<p>This folder is too large to list.</p>\n");
    }
    html.into_bytes()
}

fn encode_name(out: &mut String, name: &str) {
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
}

fn escape_html(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            ch => out.push(ch),
        }
    }
}
