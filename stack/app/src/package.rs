// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! What a package is made from: its settings checked, and for a macOS app its
//! `Info.plist` and its icon. Pure. Issue #355. `deb` and `rpm` make the Linux
//! packages, `msi` the Windows one.
//!
//! An app on macOS is a folder, `NAME.app`, that the system shows as one
//! file: `Contents/Info.plist` says what it is, `Contents/MacOS/` has the
//! program and `Contents/Resources/` the icon and the app's own files.

/// The settings file `package` reads when no `--config` is given.
pub const DEFAULT_CONFIG: &str = "app.json";

/// The oldest macOS an app says it runs on when its settings name none: the
/// first for both kinds of Mac.
pub const DEFAULT_MACOS: &str = "11.0";

/// The most characters in an app's name. The menu bar cuts off longer ones.
pub const MAX_NAME: usize = 64;

/// The settings file. Paths are from the folder the file is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// The name the user sees: "Shop".
    pub name: String,
    /// The name the system knows it by, never changed once users have it: "com.example.shop".
    pub id: String,
    /// "1.4.2": one to three numbers.
    pub version: String,
    /// A square PNG of 128, 256, 512 or 1024 pixels.
    pub icon: Option<String>,
    /// A folder whose files go into the package's `Resources`.
    pub resources: Option<String>,
    /// The oldest macOS it runs on.
    pub macos: Option<String>,
    /// "Copyright 2026 Example", for the About panel.
    pub copyright: Option<String>,
    /// Who to write to about a Linux package: "Example <shop@example.com>".
    pub maintainer: Option<String>,
    /// What the app is, in one line, for a Linux package.
    pub description: Option<String>,
    /// The Debian packages the program needs: "libc6 (>= 2.34), libssl3".
    pub depends: Option<String>,
    /// The terms users get the app under, for a `.rpm`: "Apache-2.0".
    pub license: Option<String>,
    /// What a `.rpm` needs, by Fedora's names: "glibc >= 2.34, openssl-libs".
    pub requires: Option<String>,
    /// Why the app wants the camera. macOS shows it when it asks the user, and
    /// does not ask without it.
    pub camera: Option<String>,
    /// Why the app wants the microphone.
    pub microphone: Option<String>,
}

/// Every key of the settings file, each a string. The first three are required.
pub const KEYS: [&str; 14] = [
    "name", "id", "version", "icon", "resources", "macos", "copyright", "maintainer", "description", "depends", "license", "requires", "camera",
    "microphone",
];

/// Only macOS can sign an app and make a disk image. Refused before anything is
/// written, so nobody ships an app that they take for signed.
pub fn tools_here(mac: bool, asked: bool) -> Result<(), String> {
    if asked && !mac { Err("--dmg and --sign need macOS and its tools".into()) } else { Ok(()) }
}

/// The settings in `text`, or why they can't be used.
pub fn config(text: &str) -> Result<Config, String> {
    let value: json::Value = json::from_str(text).map_err(|e| format!("not JSON: {e:?}"))?;
    let json::Value::Object(entries) = &value else {
        return Err("not a JSON object".into());
    };
    // Checked here and not by json's record!, whose errors do not say which key.
    for (key, value) in entries {
        if !KEYS.contains(&key.as_str()) {
            return Err(format!("{key}: not one of {}", KEYS.join(", ")));
        }
        if value.as_str().is_none() {
            return Err(format!("{key}: not a string"));
        }
    }
    let given = |key: &str| value.get(key).and_then(|v| v.as_str()).map(String::from);
    let required = |key: &str| given(key).ok_or_else(|| format!("{key}: missing"));
    let config = Config {
        name: required("name")?,
        id: required("id")?,
        version: required("version")?,
        icon: given("icon"),
        resources: given("resources"),
        macos: given("macos"),
        copyright: given("copyright"),
        maintainer: given("maintainer"),
        description: given("description"),
        depends: given("depends"),
        license: given("license"),
        requires: given("requires"),
        camera: given("camera"),
        microphone: given("microphone"),
    };
    if !valid_app_name(&config.name) {
        return Err(format!("name: {:?} can't be an app's name: no \"/\", \":\" or control character, no dot or space at either end, at most {MAX_NAME} characters", config.name));
    }
    if !valid_id(&config.id) {
        return Err(format!("id: {:?} is not like \"com.example.shop\": letters, digits and hyphens in at least two parts", config.id));
    }
    for (key, version) in [("version", Some(&config.version)), ("macos", config.macos.as_ref())] {
        if version.is_some_and(|v| !valid_version(v)) {
            return Err(format!("{key}: {:?} is not one to three numbers with dots between", version.map_or("", |v| v)));
        }
    }
    if config.copyright.as_ref().is_some_and(|text| text.chars().any(char::is_control)) {
        return Err("copyright: a control character".into());
    }
    for (key, why) in [("camera", &config.camera), ("microphone", &config.microphone)] {
        if why.as_ref().is_some_and(|text| text.trim().is_empty() || text.chars().any(char::is_control)) {
            return Err(format!("{key}: not one line that says why the app wants it"));
        }
    }
    if config.maintainer.as_ref().is_some_and(|text| !valid_maintainer(text)) {
        return Err(format!("maintainer: {:?} is not like \"Example <shop@example.com>\"", config.maintainer.unwrap_or_default()));
    }
    for (key, text) in [("description", &config.description), ("license", &config.license)] {
        if text.as_ref().is_some_and(|text| text.trim() != text || text.is_empty() || text.chars().any(char::is_control)) {
            return Err(format!("{key}: not one line of text"));
        }
    }
    if config.depends.as_ref().is_some_and(|text| !valid_depends(text)) {
        return Err(format!("depends: {:?} is not like \"libc6 (>= 2.34), libssl3\"", config.depends.unwrap_or_default()));
    }
    if config.requires.as_ref().is_some_and(|text| requirements(text).is_none()) {
        return Err(format!("requires: {:?} is not like \"glibc >= 2.34, openssl-libs\"", config.requires.unwrap_or_default()));
    }
    Ok(config)
}

/// A name that is one folder's name on macOS, wherever the app is copied, and
/// can't be mistaken for a hidden file.
pub fn valid_app_name(name: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| c == '.' || c.is_whitespace());
    !edge(name.chars().next())
        && !edge(name.chars().next_back())
        && name.chars().count() <= MAX_NAME
        && !name.chars().any(|c| c.is_control() || matches!(c, '/' | ':'))
}

/// `com.example.shop`: what macOS allows in a bundle identifier.
pub fn valid_id(id: &str) -> bool {
    let part = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    id.len() <= 155 && id.contains('.') && id.split('.').all(part)
}

/// One to three numbers, none with a leading zero or longer than four digits.
pub fn valid_version(version: &str) -> bool {
    let number = |n: &str| (1..=4).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'));
    version.split('.').count() <= 3 && version.split('.').all(number)
}

/// `Example <shop@example.com>`: a name and an address on one line.
pub fn valid_maintainer(text: &str) -> bool {
    let Some((name, address)) = text.strip_suffix('>').and_then(|t| t.split_once(" <")) else { return false };
    let plain = |part: &str| !part.is_empty() && !part.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '<' | '>' | '@' | ','));
    !name.is_empty()
        && name.trim() == name
        && !name.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | '@' | ','))
        && address.split_once('@').is_some_and(|(user, host)| plain(user) && plain(host))
}

/// Package names between commas or bars, each with at most one version in
/// parentheses. Whether such a package exists is for the user's system to say.
pub fn valid_depends(text: &str) -> bool {
    let word = |word: &str, more: &[u8]| {
        word.starts_with(|c: char| c.is_ascii_alphanumeric())
            && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+-.".contains(&b) || more.contains(&b))
    };
    text.split([',', '|']).all(|one| {
        let one = one.strip_prefix(' ').unwrap_or(one);
        let one = one.strip_suffix(' ').unwrap_or(one);
        match one.split_once(" (") {
            None => word(one, b""),
            Some((name, version)) => {
                let version = version.strip_suffix(')').and_then(|v| v.split_once(' '));
                word(name, b"")
                    && version.is_some_and(|(sign, v)| {
                        matches!(sign, "<<" | "<=" | "=" | ">=" | ">>") && word(v, b"~:ABCDEFGHIJKLMNOPQRSTUVWXYZ")
                    })
            }
        }
    })
}

/// What a `.rpm` needs: each name with a sign and a version, or with two empty
/// texts. `None` if `text` is not such names between commas. A name may be a
/// package, a file (`/bin/sh`) or a library (`libssl.so.3()(64bit)`).
pub fn requirements(text: &str) -> Option<Vec<(&str, &str, &str)>> {
    let word = |word: &str, first: &[u8], more: &[u8]| {
        word.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || first.contains(&b)) && word.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b))
    };
    let name = |name: &str| word(name, b"/", b"/+-._():") && !name.starts_with("rpmlib(");
    text.split(',')
        .map(|one| match one.strip_prefix(' ').unwrap_or(one).split(' ').collect::<Vec<_>>()[..] {
            [one] if name(one) => Some((one, "", "")),
            [one, sign @ ("<" | "<=" | "=" | ">=" | ">"), version] if name(one) && word(version, b"", b".-_+~^:") => Some((one, sign, version)),
            _ => None,
        })
        .collect()
}

/// The name of the icon's file in `Contents/Resources`.
pub const ICON: &str = "AppIcon.icns";

/// `Contents/Info.plist` for the program file `program`.
pub fn info_plist(config: &Config, program: &str) -> String {
    let mut keys = vec![
        ("CFBundleDevelopmentRegion", "en"),
        ("CFBundleDisplayName", &config.name),
        ("CFBundleExecutable", program),
        ("CFBundleIdentifier", &config.id),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", &config.name),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", &config.version),
        ("CFBundleVersion", &config.version),
        ("LSMinimumSystemVersion", config.macos.as_deref().unwrap_or(DEFAULT_MACOS)),
    ];
    if config.icon.is_some() {
        keys.push(("CFBundleIconFile", ICON));
    }
    if let Some(copyright) = &config.copyright {
        keys.push(("NSHumanReadableCopyright", copyright));
    }
    for permission in permissions(config) {
        keys.push((permission.plist, permission.why));
    }
    keys.sort();
    let mut out = String::from(PLIST_START);
    for (key, value) in keys {
        out.push_str(&format!("  <key>{key}</key>\n  <string>{}</string>\n", escape(value)));
    }
    // Without it the window is drawn small and scaled up, so its text is blurred.
    out.push_str("  <key>NSHighResolutionCapable</key>\n  <true/>\n</dict>\n</plist>\n");
    out
}

/// A permission the app declares.
struct Permission<'a> {
    /// The key of `Info.plist` for the reason.
    plist: &'static str,
    /// What the signature has to say, for the hardened runtime to let the app ask.
    entitlement: &'static str,
    why: &'a str,
}

fn permissions(config: &Config) -> impl Iterator<Item = Permission<'_>> {
    let camera = ("NSCameraUsageDescription", "com.apple.security.device.camera", &config.camera);
    let microphone = ("NSMicrophoneUsageDescription", "com.apple.security.device.audio-input", &config.microphone);
    [camera, microphone].into_iter().filter_map(|(plist, entitlement, why)| Some(Permission { plist, entitlement, why: why.as_deref()? }))
}

/// The property list to sign the app with, if it declares a permission.
pub fn entitlements(config: &Config) -> Option<String> {
    let keys: String = permissions(config).map(|p| format!("  <key>{}</key>\n  <true/>\n", p.entitlement)).collect();
    (!keys.is_empty()).then(|| format!("{PLIST_START}{keys}</dict>\n</plist>\n"))
}

const PLIST_START: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
    <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
    <plist version=\"1.0\">\n<dict>\n";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The identifier in an `Info.plist` that `info_plist` wrote.
pub fn plist_id(plist: &str) -> Option<&str> {
    let (_, rest) = plist.split_once("<key>CFBundleIdentifier</key>\n  <string>")?;
    Some(rest.split_once("</string>")?.0)
}

/// The width and height that a PNG image says it has.
pub fn png_size(png: &[u8]) -> Result<(u32, u32), String> {
    let header = png.get(..24).filter(|h| h.starts_with(b"\x89PNG\r\n\x1a\n") && &h[12..16] == b"IHDR").ok_or("not a PNG image")?;
    let side = |at: usize| u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    Ok((side(16), side(20)))
}

/// The PNG `png` as a macOS icon file, which holds PNG images by size.
/// macOS scales the one image to the smaller sizes it shows.
pub fn icns(png: &[u8]) -> Result<Vec<u8>, String> {
    let (width, height) = png_size(png)?;
    let kind = match (width, height) {
        (128, 128) => b"ic07",
        (256, 256) => b"ic08",
        (512, 512) => b"ic09",
        (1024, 1024) => b"ic10",
        _ => return Err(format!("{width} by {height} pixels; an icon is square, of 128, 256, 512 or 1024")),
    };
    let entry = u32::try_from(png.len()).ok().and_then(|n| n.checked_add(16)).ok_or("larger than an icon file can hold")?;
    let mut out = Vec::with_capacity(png.len() + 16);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&entry.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(&(entry - 8).to_be_bytes());
    out.extend_from_slice(png);
    Ok(out)
}
