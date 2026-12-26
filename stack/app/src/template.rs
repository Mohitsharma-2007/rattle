// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The starter app that `new` writes, and the rule for an app's name. Pure.

/// The longest name an app may have.
pub const MAX_NAME: usize = 64;

/// Whether `name` may name an app: lowercase ASCII letters, digits and
/// hyphens, starting with a letter, not ending in a hyphen, at most
/// `MAX_NAME` long. Such a name is safe as a folder and in HTML as it is.
pub fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_NAME
        && bytes[0].is_ascii_lowercase()
        && bytes[bytes.len() - 1] != b'-'
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// The files of a new app called `name`, as (path in its folder, text), or
/// `None` if the name is not valid.
pub fn files(name: &str) -> Option<Vec<(&'static str, String)>> {
    if !valid_name(name) {
        return None;
    }
    let page = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name}</title>
<link rel="stylesheet" href="assets/style.css">
</head>
<body>
<main>
<h1>{name}</h1>
<p>Change <code>assets/app.js</code> and reload.</p>
<button id="count" type="button" disabled>Clicked 0 times</button>
</main>
<script type="module" src="assets/app.js"></script>
</body>
</html>
"#
    );
    let style = "body {\n  font: 1rem/1.5 system-ui, sans-serif;\n  margin: 0 auto;\n  max-width: 40rem;\n  padding: 1rem;\n}\n\nbutton {\n  font: inherit;\n  padding: 0.5rem 1rem;\n}\n";
    let script = "import { label } from \"./label.js\";\n\nconst button = document.getElementById(\"count\");\nlet clicks = 0;\nbutton.addEventListener(\"click\", () => {\n  clicks += 1;\n  button.textContent = label(clicks);\n});\n// The page shows the button before this script has loaded. It can be pressed from here on, so no click is lost.\nbutton.disabled = false;\n";
    let label = "export function label(clicks) {\n  return `Clicked ${clicks} ${clicks === 1 ? \"time\" : \"times\"}`;\n}\n";
    let readme = format!(
        "# {name}\n\n- `app serve {name}` serves it at http://127.0.0.1:8000/ while you change it.\n- `app bundle {name}` writes `{name}/dist`, to put on a host: the assets get\n  their content's hash in their names, so a browser may keep them for good.\n"
    );
    Some(vec![
        ("index.html", page),
        ("assets/style.css", style.to_string()),
        ("assets/app.js", script.to_string()),
        ("assets/label.js", label.to_string()),
        ("README.md", readme),
    ])
}
