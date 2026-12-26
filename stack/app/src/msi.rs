// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! What goes into a `.msi`, the package that Windows installs. Pure: files in,
//! the package's bytes out, the same bytes each time. Issue #355.
//!
//! A `.msi` is a small database in a compound file (`compound`): tables that say
//! which folders, files and shortcuts there are and which steps install them,
//! and beside them a cabinet (`cabinet`) with the files. It installs for everyone
//! who uses the computer:
//!
//! - `Program Files\NAME\bin\PROGRAM.exe`;
//! - `Program Files\NAME\Resources\`, which the program finds at `..\Resources`
//!   from its own folder, as it does in a macOS app;
//! - a shortcut in the Start menu, with the icon.
//!
//! No program or script of the package runs when it is installed or removed.

use std::collections::{HashMap, HashSet};

use crate::deb::{File, TIME};
use crate::package::Config;
use crate::{cabinet, compound};

/// A finished package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msi {
    /// `Shop-1.0-x64.msi`
    pub name: String,
    pub bytes: Vec<u8>,
}

/// A kind of Windows computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Processor {
    /// In the package's name.
    pub name: &'static str,
    /// What Windows calls it in a package.
    template: &'static str,
    /// The oldest version of the installer that knows it, times 100.
    installer: i32,
    /// The property with the folder that programs go into.
    programs: &'static str,
    /// The attribute of a component that is for 64 bits.
    component: i32,
}

const X64: Processor = Processor { name: "x64", template: "x64", installer: 200, programs: "ProgramFiles64Folder", component: 256 };
const ARM64: Processor = Processor { name: "arm64", template: "Arm64", installer: 500, programs: "ProgramFiles64Folder", component: 256 };
const X86: Processor = Processor { name: "x86", template: "Intel", installer: 200, programs: "ProgramFilesFolder", component: 0 };

/// The longest path that Windows Installer can write.
const MAX_PATH: usize = 259;

/// The longest text that the database's columns are made for.
const MAX_TEXT: usize = 255;

/// The package of the program `bytes`, whose file name is `program`.
pub fn build(config: &Config, program: &str, bytes: &[u8], icon: Option<&[u8]>, resources: &[File]) -> Result<Msi, String> {
    let maintainer = config.maintainer.as_deref().ok_or("maintainer: missing, and a .msi needs it")?;
    let company = maintainer.split_once(" <").map_or(maintainer, |(name, _)| name);
    let description = config.description.as_deref().unwrap_or("");
    for (key, text) in [("maintainer", company), ("description", description)] {
        if text.chars().count() > MAX_TEXT {
            return Err(format!("{key}: more than {MAX_TEXT} characters, which a .msi can't hold"));
        }
    }
    let mut version = config.version.split('.').map(|n| n.parse::<u32>().unwrap_or(u32::MAX));
    if version.by_ref().take(2).any(|n| n > 255) {
        return Err(format!("version: {:?} has a first or second number over 255, and Windows can't compare it", config.version));
    }
    let processor = processor(bytes)?;
    if !program.to_ascii_lowercase().ends_with(".exe") {
        return Err(format!("{program:?} can't be started on Windows: its name has to end in .exe"));
    }

    let mut layout = Layout::new(&config.name)?;
    layout.file(&format!("bin/{program}"), bytes)?;
    let mut resources: Vec<&File> = resources.iter().collect();
    resources.sort_by(|a, b| a.path.cmp(&b.path));
    for file in resources {
        layout.file(&format!("Resources/{}", file.path), &file.bytes)?;
    }
    let keys: Vec<String> = (0..layout.files.len()).map(|at| format!("f{at}")).collect();
    let files: Vec<(&str, &[u8])> = keys.iter().map(String::as_str).zip(layout.files.iter().map(|file| file.bytes)).collect();
    let packed = cabinet::write(&files).ok_or("larger than a .msi can hold")?;
    let icon = icon.map(ico).transpose().map_err(|e| format!("icon: {e}"))?;

    let about = About { config, company, description, processor };
    let write = |product: &str, package: &str| {
        let tables = tables(&about, &layout, icon.is_some(), product);
        let mut streams = database(&tables)?;
        streams.push((stream_name("app.cab"), packed.clone()));
        if let Some(icon) = &icon {
            streams.push((stream_name(&format!("Icon.{ICON}")), icon.clone()));
        }
        streams.push(("\u{5}SummaryInformation".into(), summary(&about, package)));
        Ok::<_, String>(compound::write(&CLASS, &streams))
    };
    // Windows knows a product and a package by identifiers. Both come from all that
    // is in the package, so another build is another product, which replaces the one
    // before it, and the same build is the same.
    let digest = crypto::sha256(&write("", "")?);
    let bytes = write(&identifier(&[b"product", &digest]), &identifier(&[b"package", &digest]))?;
    Ok(Msi { name: format!("{}-{}-{}.msi", config.name, config.version, processor.name), bytes })
}

/// The kind of computer that `program` is for, from its header.
pub fn processor(program: &[u8]) -> Result<Processor, String> {
    let other = "not a program for Windows: build it for Windows first";
    let at = program.get(60..64).filter(|_| program.starts_with(b"MZ")).ok_or(other)?;
    let at = u32::from_le_bytes([at[0], at[1], at[2], at[3]]) as usize;
    let header = program.get(at..).and_then(|rest| rest.get(..6)).filter(|h| h.starts_with(b"PE\0\0")).ok_or(other)?;
    match u16::from_le_bytes([header[4], header[5]]) {
        0x8664 => Ok(X64),
        0xaa64 => Ok(ARM64),
        0x014c => Ok(X86),
        machine => Err(format!("a program for a processor this can't package (PE machine {machine:#06x})")),
    }
}

/// A name that Windows takes for one file or folder.
pub fn valid_name(name: &str) -> bool {
    // These are devices, with whatever ending.
    let base = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(&base[..], "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|kind| base.strip_prefix(kind).is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")));
    !name.is_empty() && !device && !name.ends_with(['.', ' ']) && !name.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
}

/// The folders and files under the app's own folder.
struct Layout<'a> {
    app: String,
    /// The number of the folder that each is in, and its name. Number 0 is the app's own.
    folders: Vec<(usize, String)>,
    files: Vec<Placed<'a>>,
    /// The folders by path in small letters, as Windows doesn't tell letters by case.
    known: HashMap<String, usize>,
    taken: HashSet<String>,
}

struct Placed<'a> {
    folder: usize,
    name: String,
    path: String,
    bytes: &'a [u8],
}

impl<'a> Layout<'a> {
    fn new(app: &str) -> Result<Self, String> {
        if !valid_name(app) {
            return Err(format!("name: {app:?} can't be a folder's name on Windows"));
        }
        Ok(Layout { app: app.into(), folders: vec![(0, app.into())], files: Vec::new(), known: HashMap::new(), taken: HashSet::new() })
    }

    fn file(&mut self, path: &str, bytes: &'a [u8]) -> Result<(), String> {
        if !path.split('/').all(valid_name) {
            return Err(format!("{path:?}: not a path Windows can hold"));
        }
        // The folder for programs with the longer name, that of a 32-bit one.
        let whole = format!("C:\\Program Files (x86)\\{}\\{path}", self.app);
        if whole.encode_utf16().count() > MAX_PATH {
            return Err(format!("{path}: more than {MAX_PATH} characters once installed, which Windows Installer can't write"));
        }
        let mut folder = 0;
        for (at, _) in path.match_indices('/') {
            let lower = path[..at].to_lowercase();
            if self.taken.contains(&lower) {
                return Err(format!("{}: both a file and a folder on Windows", &path[..at]));
            }
            let name = path[..at].rsplit('/').next().unwrap_or("");
            let next = self.folders.len();
            folder = *self.known.entry(lower).or_insert_with(|| {
                self.folders.push((folder, name.into()));
                next
            });
        }
        let lower = path.to_lowercase();
        if self.known.contains_key(&lower) {
            return Err(format!("{path}: both a file and a folder on Windows"));
        }
        if !self.taken.insert(lower.clone()) {
            return Err(format!("{path}: given twice, as Windows doesn't tell capitals from small letters"));
        }
        let name = path.rsplit('/').next().unwrap_or("").into();
        self.files.push(Placed { folder, name, path: lower, bytes });
        Ok(())
    }
}

/// What the tables say of the app.
struct About<'a> {
    config: &'a Config,
    company: &'a str,
    description: &'a str,
    processor: Processor,
}

/// An identifier made from `parts`: the same for the same ones.
fn identifier(parts: &[&[u8]]) -> String {
    let mut text = b"openrattle app package --msi".to_vec();
    for part in parts {
        text.extend_from_slice(&(part.len() as u64).to_le_bytes());
        text.extend_from_slice(part);
    }
    let mut id = crypto::sha256(&text);
    // Version 8: made in a way of one's own (RFC 9562).
    id[6] = id[6] & 0x0f | 0x80;
    id[8] = id[8] & 0x3f | 0x80;
    let hex: String = id[..16].iter().map(|b| format!("{b:02X}")).collect();
    format!("{{{}-{}-{}-{}-{}}}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// The value of one column in one row.
enum Cell {
    Text(String),
    Number(i32),
    /// The bytes are in a stream of their own.
    Stream,
    Nothing,
}

fn text(text: impl Into<String>) -> Cell {
    Cell::Text(text.into())
}

struct Table {
    name: &'static str,
    columns: &'static [(&'static str, u16)],
    rows: Vec<Vec<Cell>>,
}

// The kind of a column, as the database writes it.
const KEY: u16 = 0x2000;
/// May be empty.
const MAYBE: u16 = 0x1000;
/// Shown to people, so a translation may change it.
const SHOWN: u16 = 0x0200;
/// A text; the longest one is added.
const TEXT: u16 = 0x0d00;
const SHORT: u16 = 0x0502;
const LONG: u16 = 0x0104;
const STREAM: u16 = 0x0900;

/// The name of the icon in the database.
const ICON: &str = "app.ico";

/// A name with its short form before it, which the installer uses only where
/// it is told to use short names.
fn both(short: String, name: &str) -> Cell {
    Cell::Text(format!("{short}|{name}"))
}

fn tables(about: &About, layout: &Layout, icon: bool, product: &str) -> Vec<Table> {
    let About { config, company, description, processor } = about;
    let family = identifier(&[b"family", config.id.to_ascii_lowercase().as_bytes()]);
    let folder = |at: usize| if at == 0 { "INSTALLDIR".to_string() } else { format!("d{at}") };
    let icon_name = || if icon { text(ICON) } else { Cell::Nothing };

    let mut properties = vec![
        ("ALLUSERS", "1"),
        // There is nothing to choose in this package, only to repair or remove.
        ("ARPNOMODIFY", "1"),
        ("INSTALLLEVEL", "1"),
        ("Manufacturer", company),
        ("ProductCode", product),
        ("ProductLanguage", "1033"),
        ("ProductName", &config.name),
        ("ProductVersion", &config.version),
        // Every file is replaced, also one that says it is newer: only this app's are here.
        ("REINSTALLMODE", "amus"),
        ("SecureCustomProperties", "INSTALLDIR;NEWER;OLDER"),
        ("UpgradeCode", &family),
    ];
    if icon {
        properties.push(("ARPPRODUCTICON", ICON));
    }
    if !description.is_empty() {
        properties.push(("ARPCOMMENTS", description));
    }

    let mut directories = vec![
        vec![text("TARGETDIR"), Cell::Nothing, text("SourceDir")],
        vec![text(processor.programs), text("TARGETDIR"), text(".")],
        vec![text("ProgramMenuFolder"), text("TARGETDIR"), text(".")],
    ];
    for (at, (parent, name)) in layout.folders.iter().enumerate() {
        let parent = if at == 0 { processor.programs.to_string() } else { folder(*parent) };
        directories.push(vec![text(folder(at)), text(parent), both(format!("D{at}"), name)]);
    }

    let (mut components, mut parts, mut files) = (Vec::new(), Vec::new(), Vec::new());
    for (at, file) in layout.files.iter().enumerate() {
        let id = identifier(&[b"component", family.as_bytes(), processor.name.as_bytes(), file.path.as_bytes()]);
        components.push(vec![text(format!("c{at}")), text(id), text(folder(file.folder)), Cell::Number(processor.component), Cell::Nothing, text(format!("f{at}"))]);
        parts.push(vec![text("App"), text(format!("c{at}"))]);
        // The attribute: without this file the app is not installed.
        files.push(vec![
            text(format!("f{at}")), text(format!("c{at}")), both(format!("F{at}"), &file.name), Cell::Number(file.bytes.len() as i32), Cell::Nothing, Cell::Nothing,
            Cell::Number(512), Cell::Number(at as i32 + 1),
        ]);
    }
    let last = Cell::Number(files.len() as i32);

    let steps = |steps: &[(&str, i32)]| steps.iter().map(|&(step, at)| vec![text(step), Cell::Nothing, Cell::Number(at)]).collect();
    let step_columns: &[(&str, u16)] = &[("Action", KEY | TEXT | 72), ("Condition", MAYBE | TEXT | 255), ("Sequence", MAYBE | SHORT)];
    let mut tables = vec![
        Table {
            name: "Property",
            columns: &[("Property", KEY | TEXT | 72), ("Value", SHOWN | TEXT)],
            rows: properties.into_iter().filter(|(_, value)| !value.is_empty()).map(|(name, value)| vec![text(name), text(value)]).collect(),
        },
        Table {
            name: "Directory",
            columns: &[("Directory", KEY | TEXT | 72), ("Directory_Parent", MAYBE | TEXT | 72), ("DefaultDir", SHOWN | TEXT | 255)],
            rows: directories,
        },
        Table {
            name: "Component",
            columns: &[
                ("Component", KEY | TEXT | 72), ("ComponentId", MAYBE | TEXT | 38), ("Directory_", TEXT | 72), ("Attributes", SHORT),
                ("Condition", MAYBE | TEXT | 255), ("KeyPath", MAYBE | TEXT | 72),
            ],
            rows: components,
        },
        Table {
            name: "Feature",
            columns: &[
                ("Feature", KEY | TEXT | 38), ("Feature_Parent", MAYBE | TEXT | 38), ("Title", MAYBE | SHOWN | TEXT | 64), ("Description", MAYBE | SHOWN | TEXT | 255),
                ("Display", MAYBE | SHORT), ("Level", SHORT), ("Directory_", MAYBE | TEXT | 72), ("Attributes", SHORT),
            ],
            rows: vec![vec![
                text("App"), Cell::Nothing, text(&config.name), Cell::Nothing, Cell::Number(1), Cell::Number(1), text("INSTALLDIR"), Cell::Number(0),
            ]],
        },
        Table { name: "FeatureComponents", columns: &[("Feature_", KEY | TEXT | 38), ("Component_", KEY | TEXT | 72)], rows: parts },
        Table {
            name: "File",
            columns: &[
                ("File", KEY | TEXT | 72), ("Component_", TEXT | 72), ("FileName", SHOWN | TEXT | 255), ("FileSize", LONG), ("Version", MAYBE | TEXT | 72),
                ("Language", MAYBE | TEXT | 20), ("Attributes", MAYBE | SHORT), ("Sequence", SHORT),
            ],
            rows: files,
        },
        Table {
            name: "Media",
            columns: &[
                ("DiskId", KEY | SHORT), ("LastSequence", SHORT), ("DiskPrompt", MAYBE | SHOWN | TEXT | 64), ("Cabinet", MAYBE | TEXT | 255),
                ("VolumeLabel", MAYBE | TEXT | 32), ("Source", MAYBE | TEXT | 72),
            ],
            // The sign says that the cabinet is a stream of this file.
            rows: vec![vec![Cell::Number(1), last, Cell::Nothing, text("#app.cab"), Cell::Nothing, Cell::Nothing]],
        },
        Table {
            name: "Shortcut",
            columns: &[
                ("Shortcut", KEY | TEXT | 72), ("Directory_", TEXT | 72), ("Name", SHOWN | TEXT | 128), ("Component_", TEXT | 72), ("Target", TEXT | 72),
                ("Arguments", MAYBE | TEXT | 255), ("Description", MAYBE | SHOWN | TEXT | 255), ("Hotkey", MAYBE | SHORT), ("Icon_", MAYBE | TEXT | 72),
                ("IconIndex", MAYBE | SHORT), ("ShowCmd", MAYBE | SHORT), ("WkDir", MAYBE | TEXT | 72),
            ],
            rows: vec![vec![
                text("App"), text("ProgramMenuFolder"), both("S0".into(), &config.name), text("c0"), text("[#f0]"), Cell::Nothing,
                if description.is_empty() { Cell::Nothing } else { text(*description) }, Cell::Nothing, icon_name(), Cell::Nothing, Cell::Nothing, text(folder(1)),
            ]],
        },
        Table {
            name: "Upgrade",
            columns: &[
                ("UpgradeCode", KEY | TEXT | 38), ("VersionMin", KEY | MAYBE | TEXT | 20), ("VersionMax", KEY | MAYBE | TEXT | 20), ("Language", KEY | MAYBE | TEXT | 255),
                ("Attributes", KEY | LONG), ("Remove", MAYBE | TEXT | 255), ("ActionProperty", TEXT | 72),
            ],
            rows: vec![
                // Up to this version and with it: another build of the same version is replaced too.
                vec![text(&family), text("0"), text(&config.version), Cell::Nothing, Cell::Number(0x300), Cell::Nothing, text("OLDER")],
                // After this version, which is only looked for.
                vec![text(&family), text(&config.version), Cell::Nothing, Cell::Nothing, Cell::Number(2), Cell::Nothing, text("NEWER")],
            ],
        },
        Table {
            name: "LaunchCondition",
            columns: &[("Condition", KEY | TEXT | 255), ("Description", SHOWN | TEXT | 255)],
            rows: vec![vec![text("Installed OR NOT NEWER"), text("A newer version of [ProductName] is already installed.")]],
        },
        Table {
            name: "InstallExecuteSequence",
            columns: step_columns,
            rows: steps(&[
                ("FindRelatedProducts", 25), ("LaunchConditions", 100), ("ValidateProductID", 700), ("CostInitialize", 800), ("FileCost", 900), ("CostFinalize", 1000),
                ("InstallValidate", 1400), ("InstallInitialize", 1500), ("RemoveExistingProducts", 1501), ("ProcessComponents", 1600), ("UnpublishFeatures", 1800),
                ("RemoveShortcuts", 3200), ("RemoveFiles", 3500), ("InstallFiles", 4000), ("CreateShortcuts", 4500), ("RegisterUser", 6000), ("RegisterProduct", 6100),
                ("PublishFeatures", 6300), ("PublishProduct", 6400), ("InstallFinalize", 6600),
            ]),
        },
        // What runs before the installer asks to change the computer.
        Table {
            name: "InstallUISequence",
            columns: step_columns,
            rows: steps(&[
                ("FindRelatedProducts", 25), ("LaunchConditions", 100), ("ValidateProductID", 700), ("CostInitialize", 800), ("FileCost", 900), ("CostFinalize", 1000),
                ("ExecuteAction", 1300),
            ]),
        },
    ];
    if icon {
        tables.push(Table { name: "Icon", columns: &[("Name", KEY | TEXT | 72), ("Data", STREAM)], rows: vec![vec![text(ICON), Cell::Stream]] });
    }
    tables
}

/// The texts of the database, each once, by number from 1.
#[derive(Default)]
struct Strings {
    list: Vec<(String, u32)>,
    known: HashMap<String, u32>,
}

impl Strings {
    fn number(&mut self, text: &str) -> u32 {
        // An empty text is none.
        if text.is_empty() {
            return 0;
        }
        let number = *self.known.entry(text.into()).or_insert_with(|| {
            self.list.push((text.into(), 0));
            self.list.len() as u32
        });
        self.list[number as usize - 1].1 += 1;
        number
    }

    /// The code page: any for ASCII, else UTF-8.
    fn page(&self) -> u32 {
        if self.list.iter().all(|(text, _)| text.is_ascii()) { 0 } else { UTF8 }
    }
}

const UTF8: u32 = 65001;

/// The streams of a database with `tables`.
fn database(tables: &[Table]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut strings = Strings::default();
    let columns = tables.iter().flat_map(|table| {
        let row = |(at, (name, kind)): (usize, &(&str, u16))| vec![text(table.name), Cell::Number(at as i32 + 1), text(*name), Cell::Number(i32::from(*kind))];
        table.columns.iter().enumerate().map(row)
    });
    // The two tables that say which tables there are.
    let about = [
        Table { name: "_Tables", columns: &[("Name", KEY | TEXT | 64)], rows: tables.iter().map(|table| vec![text(table.name)]).collect() },
        Table {
            name: "_Columns",
            columns: &[("Table", KEY | TEXT | 64), ("Number", KEY | SHORT), ("Name", TEXT | 64), ("Type", SHORT)],
            rows: columns.collect(),
        },
    ];
    let mut out: Vec<(String, Vec<u8>)> = about.iter().chain(tables).map(|table| (table_name(table.name), table.bytes(&mut strings))).collect();
    // The numbers have 16 bits. A file needs four texts of its own, so this
    // also keeps the numbers of the files under the 15 bits that they have.
    if strings.list.len() > usize::from(u16::MAX) {
        return Err("more files than a .msi can hold".into());
    }
    let (mut pool, mut data) = (strings.page().to_le_bytes().to_vec(), Vec::new());
    for (text, uses) in &strings.list {
        pool.extend_from_slice(&(text.len() as u16).to_le_bytes());
        pool.extend_from_slice(&(*uses as u16).to_le_bytes());
        data.extend_from_slice(text.as_bytes());
    }
    out.push((table_name("_StringPool"), pool));
    out.push((table_name("_StringData"), data));
    Ok(out)
}

impl Table {
    /// The rows, sorted by their key, column by column.
    fn bytes(&self, strings: &mut Strings) -> Vec<u8> {
        let number = |cell: &Cell, kind: u16| match cell {
            Cell::Text(text) => strings.number(text),
            Cell::Stream => 1,
            Cell::Nothing => 0,
            // So that no number is 0, which is nothing.
            Cell::Number(n) if kind & 0xff == 4 => *n as u32 ^ 0x8000_0000,
            Cell::Number(n) => *n as u32 ^ 0x8000,
        };
        let mut number = number;
        let mut rows: Vec<Vec<u32>> = self.rows.iter().map(|row| row.iter().zip(self.columns).map(|(cell, (_, kind))| number(cell, *kind)).collect()).collect();
        // The columns of the key come first in every table.
        let keys = self.columns.iter().filter(|(_, kind)| kind & KEY != 0).count();
        rows.sort_by(|a, b| a[..keys].cmp(&b[..keys]));
        let mut out = Vec::new();
        for (at, (_, kind)) in self.columns.iter().enumerate() {
            let size = if *kind & !(KEY | MAYBE) == LONG { 4 } else { 2 };
            for row in &rows {
                out.extend_from_slice(&row[at].to_le_bytes()[..size]);
            }
        }
        out
    }
}

/// The name of a stream in the file: the database packs two letters into one.
pub fn stream_name(name: &str) -> String {
    let place = |c: char| "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._".find(c).map(|at| at as u32);
    let mut out = String::new();
    let mut letters = name.chars().peekable();
    while let Some(c) = letters.next() {
        let packed = place(c).map(|first| match letters.peek().and_then(|&c| place(c)) {
            Some(second) => {
                letters.next();
                0x3800 + first + (second << 6)
            }
            None => 0x4800 + first,
        });
        out.push(packed.and_then(char::from_u32).unwrap_or(c));
    }
    out
}

/// The name of a table's stream, which starts with a sign of its own.
pub fn table_name(name: &str) -> String {
    format!("\u{4840}{}", stream_name(name))
}

/// What kind of compound file a `.msi` is: 000C1084-0000-0000-C000-000000000046.
const CLASS: [u8; 16] = [0x84, 0x10, 0x0c, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];

/// What the file says of itself, which Windows reads before the tables and
/// shows in the file's properties.
fn summary(about: &About, package: &str) -> Vec<u8> {
    enum Value<'a> {
        Short(i16),
        Long(i32),
        Text(&'a str),
        Time,
    }
    let About { config, company, processor, .. } = about;
    let template = format!("{};1033", processor.template);
    let comments = config.copyright.as_deref().unwrap_or("");
    let ascii = [&config.name[..], company, comments].iter().all(|text| text.is_ascii());
    let values = [
        (1, Value::Short(if ascii { 1252 } else { UTF8 as u16 as i16 })),
        (2, Value::Text("Installation Database")),
        (3, Value::Text(&config.name)),
        (4, Value::Text(company)),
        (5, Value::Text("Installer")),
        (6, Value::Text(comments)),
        (7, Value::Text(&template)),
        (9, Value::Text(package)),
        (12, Value::Time),
        (13, Value::Time),
        (14, Value::Long(processor.installer)),
        // Long file names, and the files in a cabinet.
        (15, Value::Long(2)),
        (18, Value::Text("app package")),
        // To be opened only for reading.
        (19, Value::Long(2)),
    ];
    let (mut list, mut data) = (Vec::new(), Vec::new());
    let from = 8 + values.len() * 8;
    for (id, value) in values {
        list.extend_from_slice(&u32::to_le_bytes(id));
        list.extend_from_slice(&((from + data.len()) as u32).to_le_bytes());
        let (kind, bytes): (u32, Vec<u8>) = match value {
            Value::Short(n) => (2, n.to_le_bytes().into()),
            Value::Long(n) => (3, n.to_le_bytes().into()),
            Value::Text(text) => (30, [&(text.len() as u32 + 1).to_le_bytes(), text.as_bytes(), b"\0"].concat()),
            // In tenths of a microsecond since the year 1601.
            Value::Time => (64, ((TIME + 11_644_473_600) * 10_000_000).to_le_bytes().into()),
        };
        data.extend_from_slice(&kind.to_le_bytes());
        data.extend_from_slice(&bytes);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    // The byte order, the version, the system, no class, and one section: the
    // summary, F29F85E0-4FF9-1068-AB91-08002B27B3D9, right after this.
    let mut out = vec![0xfe, 0xff, 0, 0, 5, 1, 2, 0];
    out.resize(24, 0);
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&[0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10, 0xab, 0x91, 8, 0, 0x2b, 0x27, 0xb3, 0xd9]);
    out.extend_from_slice(&48u32.to_le_bytes());
    out.extend_from_slice(&((from + data.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(list.len() as u32 / 8).to_le_bytes());
    out.extend(list);
    out.extend(data);
    out
}

/// The PNG `png` as a Windows icon file: the largest size as a PNG, and the
/// small ones, which older programs read too, as plain pixels.
pub fn ico(png: &[u8]) -> Result<Vec<u8>, String> {
    let picture = image::png::decode(png).map_err(|e| format!("not a PNG image that can be read ({e:?})"))?;
    let side = picture.width();
    if side != picture.height() || !matches!(side, 128 | 256 | 512 | 1024) {
        return Err(format!("{side} by {} pixels; an icon is square, of 128, 256, 512 or 1024", picture.height()));
    }
    let mut images = Vec::new();
    for size in [side.min(256), 48, 32, 16] {
        let small = image::resize(&picture, size, size).ok_or("can't be made smaller")?;
        images.push((size, if size > 48 { image::png::encode(&small) } else { pixels(&small) }));
    }
    let mut out = [0u16, 1, images.len() as u16].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let mut at = 6 + images.len() * 16;
    for (size, image) in &images {
        // A side of 256 is written as 0. One plane, 32 bits a pixel.
        out.extend_from_slice(&[*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(image.len() as u32).to_le_bytes());
        out.extend_from_slice(&(at as u32).to_le_bytes());
        at += image.len();
    }
    out.extend(images.into_iter().flat_map(|(_, image)| image));
    Ok(out)
}

/// A picture as an icon holds it: a header, the rows from the last to the
/// first, and a mask that hides nothing, as the pixels have their own alpha.
fn pixels(image: &image::Image) -> Vec<u8> {
    let side = image.width();
    let mut out = Vec::new();
    // The height counts the mask.
    for number in [40, side, side * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend_from_slice(&number.to_le_bytes());
    }
    for row in image.pixels().chunks(side as usize * 4).rev() {
        out.extend(row.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
    }
    out.resize(out.len() + (side.div_ceil(32) * 4 * side) as usize, 0);
    out
}
