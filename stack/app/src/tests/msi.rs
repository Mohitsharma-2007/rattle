// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

use super::deb::{file, settings};
use super::{names, parsed};
use crate::args::Command;
use crate::msi::{Msi, build, ico, processor, stream_name, table_name, valid_name};
use crate::package::Config;
use crate::{cabinet, compound, package, run};
use std::collections::{BTreeMap, HashSet};
use std::fs;

const SHOP: &str = r#"{"name": "Tea", "id": "com.Example.shop", "version": "1.4", "copyright": "(c) 2026 A", "maintainer": "Shop <shop@example.com>",
    "description": "Sells tea"}"#;

const X64: u16 = 0x8664;
const FREE: u32 = 0xffff_ffff;
const END: u32 = 0xffff_fffe;

/// The start of a Windows program for this machine number.
fn exe(machine: u16) -> Vec<u8> {
    let mut bytes = b"MZ".to_vec();
    bytes.resize(1500, 0);
    bytes[60] = 128;
    bytes[128..132].copy_from_slice(b"PE\0\0");
    bytes[132..134].copy_from_slice(&machine.to_le_bytes());
    bytes
}

/// A picture whose first row is red and whose other rows are half-clear blue.
fn picture(side: u32) -> Vec<u8> {
    let row = |pixel: [u8; 4]| pixel.repeat(side as usize);
    let pixels = [row([255, 0, 0, 255]), row([0, 0, 255, 128]).repeat(side as usize - 1)].concat();
    image::png::encode(&image::Image::new(side, side, pixels).unwrap())
}

fn short(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn long(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn longs(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks(4).map(|four| long(four, 0)).collect()
}

/// What starts at `at` and goes on as `next` says, in units of `unit` bytes. No
/// unit may be used before.
fn follow(mut at: u32, next: &[u32], unit: usize, bytes: &[u8], used: &mut HashSet<u32>) -> Vec<u8> {
    let mut out = Vec::new();
    while at != END {
        assert!(used.insert(at), "unit {at} is used twice");
        out.extend_from_slice(&bytes[at as usize * unit..][..unit]);
        at = next[at as usize];
    }
    out
}

/// The entries of a compound file's folder under `at`, from left to right.
fn walk(folder: &[u8], at: u32, out: &mut Vec<usize>) {
    if at != FREE {
        let entry = at as usize * 128;
        walk(folder, long(folder, entry + 68), out);
        out.push(entry);
        walk(folder, long(folder, entry + 72), out);
    }
}

/// The streams of a compound file by name, as the database reads the names. Every
/// sector must have its use, and the order of the names must let a search find each.
fn streams(file: &[u8]) -> BTreeMap<String, Vec<u8>> {
    assert_eq!(&file[..8], b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
    assert_eq!([24, 26, 28, 30, 32].map(|at| short(file, at)), [0x3e, 3, 0xfffe, 9, 6]);
    assert_eq!((long(file, 56), file.len() % 512), (4096, 0));
    let sectors = &file[512..];
    let sector = |at: u32| longs(&sectors[at as usize * 512..][..512]);
    let (mut named, mut next, mut more) = (longs(&file[76..512]), long(file, 68), Vec::new());
    while next != END {
        let part = sector(next);
        named.extend(&part[..127]);
        more.push(next);
        next = part[127];
    }
    named.retain(|&at| at != FREE);
    assert_eq!((named.len() as u32, more.len() as u32), (long(file, 44), long(file, 72)));
    let table: Vec<u32> = named.iter().flat_map(|&at| sector(at)).collect();
    assert!(table[sectors.len() / 512..].iter().all(|&at| at == FREE), "a sector after the end");
    assert!(named.iter().all(|&at| table[at as usize] == 0xffff_fffd) && more.iter().all(|&at| table[at as usize] == 0xffff_fffc));

    let mut used: HashSet<u32> = named.into_iter().chain(more).collect();
    let folder = follow(long(file, 48), &table, 512, sectors, &mut used);
    let small_table = longs(&follow(long(file, 60), &table, 512, sectors, &mut used));
    assert_eq!(small_table.len() as u32, long(file, 64) * 128);
    assert_eq!((folder[66], &folder[80..96]), (5, &b"\x84\x10\x0c\0\0\0\0\0\xc0\0\0\0\0\0\0\x46"[..]));
    let small = follow(long(&folder, 116), &table, 512, sectors, &mut used);
    assert_eq!((long(&folder, 120) as usize).next_multiple_of(512), small.len());

    let mut entries = Vec::new();
    walk(&folder, long(&folder, 76), &mut entries);
    assert_eq!(entries.len(), folder.chunks(128).filter(|entry| entry[66] == 2).count(), "a stream that no search finds");
    let (mut out, mut small_used, mut last) = (BTreeMap::new(), HashSet::new(), (0, Vec::new()));
    for at in entries {
        let entry = &folder[at..at + 128];
        assert_eq!((entry[66], entry[67]), (2, 1));
        let units: Vec<u16> = (0..short(entry, 64) as usize / 2 - 1).map(|n| short(entry, n * 2)).collect();
        let name = String::from_utf16(&units).unwrap();
        let place = (units.len(), name.to_ascii_uppercase().encode_utf16().collect::<Vec<u16>>());
        assert!(place > last, "{name:?} is out of order");
        last = place;
        let size = long(entry, 120) as usize;
        let mut bytes = match size {
            0 => Vec::new(),
            1..4096 => follow(long(entry, 116), &small_table, 64, &small, &mut small_used),
            _ => follow(long(entry, 116), &table, 512, sectors, &mut used),
        };
        assert!(bytes.len() >= size && bytes.len() < size + 512);
        bytes.truncate(size);
        out.insert(letters(&name), bytes);
    }
    assert_eq!(used.len(), sectors.len() / 512, "a sector without a use");
    out
}

/// The name of a stream as people write it, with `!` before the name of a table.
fn letters(name: &str) -> String {
    let letter = |at: u32| char::from(b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._"[at as usize & 63]);
    let mut out = String::new();
    for c in name.chars() {
        match u32::from(c) {
            0x4840 => out.push('!'),
            two @ 0x3800..0x4800 => out.extend([letter(two - 0x3800), letter((two - 0x3800) >> 6)]),
            one @ 0x4800..0x4840 => out.push(letter(one - 0x4800)),
            _ => out.push(c),
        }
    }
    out
}

/// A package, read back.
struct Opened {
    streams: BTreeMap<String, Vec<u8>>,
    tables: BTreeMap<String, Vec<Vec<String>>>,
    page: u32,
}

impl Opened {
    fn read(msi: &[u8]) -> Self {
        let mut streams = streams(msi);
        let (pool, data) = (streams.remove("!_StringPool").unwrap(), streams.remove("!_StringData").unwrap());
        let (mut strings, mut uses, mut from) = (vec![""], vec![0], 0);
        for one in pool[4..].chunks(4) {
            strings.push(std::str::from_utf8(&data[from..from + short(one, 0) as usize]).unwrap());
            uses.push(short(one, 2));
            from += short(one, 0) as usize;
        }
        assert_eq!(from, data.len());
        assert_eq!(strings.iter().collect::<HashSet<_>>().len(), strings.len(), "a text is there twice");

        // The rows of a table whose columns have these kinds, and how often each text is in them.
        let mut found = vec![0; strings.len()];
        let mut rows = |name: &str, kinds: &[u16]| {
            let bytes = streams.remove(&format!("!{name}")).unwrap();
            let size = |kind: u16| if kind & 0xfff == 0x104 { 4 } else { 2 };
            let count = bytes.len() / kinds.iter().map(|&kind| size(kind)).sum::<usize>();
            let (mut raw, mut at) = (vec![Vec::new(); count], 0);
            for &kind in kinds {
                for row in &mut raw {
                    row.push(if size(kind) == 4 { long(&bytes, at) } else { u32::from(short(&bytes, at)) });
                    at += size(kind);
                }
            }
            assert_eq!(at, bytes.len());
            let keys = kinds.iter().filter(|&kind| kind & 0x2000 != 0).count();
            assert!(raw.windows(2).all(|two| two[0][..keys] < two[1][..keys]), "{name} is not sorted by its key");
            let mut cell = |value: u32, kind: u16| {
                assert!(value != 0 || kind & 0x1000 != 0, "{name} has nothing where something is needed");
                match kind & 0xd00 {
                    _ if value == 0 => String::new(),
                    0xd00 => {
                        found[value as usize] += 1;
                        strings[value as usize].to_string()
                    }
                    0x900 => "(stream)".into(),
                    0x500 => (value as i32 - 0x8000).to_string(),
                    _ => (value ^ 0x8000_0000).to_string(),
                }
            };
            raw.iter().map(|row| row.iter().zip(kinds).map(|(&value, &kind)| cell(value, kind)).collect()).collect::<Vec<Vec<String>>>()
        };
        let listed = rows("_Tables", &[0x2d40]);
        let columns = rows("_Columns", &[0x2d40, 0x2502, 0xd40, 0x502]);
        let mut tables = BTreeMap::new();
        for name in listed.into_iter().map(|mut row| row.remove(0)) {
            let kinds: Vec<u16> = columns.iter().filter(|row| row[0] == name).map(|row| row[3].parse().unwrap()).collect();
            tables.insert(name.clone(), rows(&name, &kinds));
        }
        assert_eq!(found, uses, "how often each text is used");
        assert!(streams.keys().all(|name| !name.starts_with('!')), "a table that is not listed");
        Opened { streams, tables, page: long(&pool, 0) }
    }

    /// The rows of a table in the order of their texts, with `;` between the columns.
    fn rows(&self, table: &str) -> Vec<String> {
        let mut rows: Vec<String> = self.tables[table].iter().map(|row| row.join(";")).collect();
        rows.sort();
        rows
    }

    fn property(&self, name: &str) -> &str {
        self.tables["Property"].iter().find(|row| row[0] == name).map_or("", |row| &row[1])
    }

    /// Where each file goes and its bytes, sorted by the path.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let find = |table: &str, key: &str| self.tables[table].iter().find(|row| row[0] == key).unwrap_or_else(|| panic!("{key} is not in {table}"));
        let whole = |name: &str| name.split_once('|').map_or(name, |(_, long)| long).to_string();
        let packed = unpacked(&self.streams["app.cab"]);
        let last = self.tables["Media"][0][1].parse::<usize>().unwrap();
        assert_eq!((packed.len(), self.tables["File"].len()), (last, last));
        let mut out = Vec::new();
        for (at, (key, bytes)) in packed.into_iter().enumerate() {
            let file = find("File", &key);
            assert_eq!((&file[3], &file[7]), (&bytes.len().to_string(), &(at + 1).to_string()), "{key}: its size and its place in the cabinet");
            assert!(self.tables["FeatureComponents"].iter().any(|row| row[1] == file[1]), "{key} is never installed");
            let (mut path, mut folder) = (whole(&file[2]), find("Component", &file[1])[2].clone());
            while folder != "TARGETDIR" {
                let row = find("Directory", &folder);
                let name = if row[2] == "." { folder.clone() } else { whole(&row[2]) };
                path = format!("{name}/{path}");
                folder = row[1].clone();
            }
            out.push((path, bytes));
        }
        out.sort();
        out
    }
}

/// The files of a cabinet: their names and bytes.
fn unpacked(cabinet: &[u8]) -> Vec<(String, Vec<u8>)> {
    assert_eq!((&cabinet[..8], long(cabinet, 8) as usize), (&b"MSCF\0\0\0\0"[..], cabinet.len()));
    assert_eq!((&cabinet[24..26], short(cabinet, 26), short(cabinet, 30), short(cabinet, 42)), (&[3, 1][..], 1, 0, 1));
    let (mut at, mut block, blocks) = (long(cabinet, 16) as usize, long(cabinet, 36) as usize, short(cabinet, 40));
    let mut list = Vec::new();
    for _ in 0..short(cabinet, 28) {
        assert_eq!([8, 10, 12, 14].map(|n| short(cabinet, at + n)), [0, 0x2821, 0, 0x20]);
        let name: Vec<u8> = cabinet[at + 16..].iter().copied().take_while(|&b| b != 0).collect();
        list.push((long(cabinet, at) as usize, long(cabinet, at + 4) as usize, String::from_utf8(name).unwrap()));
        at += 17 + list[list.len() - 1].2.len();
    }
    assert_eq!(at, block);
    let mut whole = Vec::new();
    for n in 1..=blocks {
        let (size, plain) = (short(cabinet, block + 4) as usize, short(cabinet, block + 6) as usize);
        let data = &cabinet[block + 8..][..size];
        assert_eq!(long(cabinet, block), cabinet::checksum(&cabinet[block + 4..block + 8], cabinet::checksum(data, 0)), "block {n}");
        assert!(size <= 32768 + 12 && (plain == 32768 || n == blocks), "block {n}");
        let bytes = compress::inflate::inflate(data.strip_prefix(b"CK").unwrap(), plain).unwrap();
        assert_eq!(bytes.len(), plain);
        whole.extend(bytes);
        block += 8 + size;
    }
    assert_eq!(block, cabinet.len());
    assert_eq!(list.iter().map(|file| file.0).sum::<usize>(), whole.len());
    list.into_iter().map(|(size, from, name)| (name, whole[from..from + size].to_vec())).collect()
}

fn config() -> Config {
    package::config(SHOP).unwrap()
}

fn shop(files: &[crate::deb::File]) -> Msi {
    build(&config(), "shop.exe", &exe(X64), None, files).unwrap()
}

#[test]
fn a_compound_file_has_its_streams_in_the_order_and_the_place_of_the_format() {
    // The capitals decide the order, and 4096 bytes are the first size with sectors of its own.
    let sizes = [("b", 4096), ("A", 4095), ("C", 4097), ("a_", 1), ("aZ", 0)];
    let given: Vec<(String, Vec<u8>)> = sizes.iter().map(|&(name, size)| (name.to_string(), vec![name.as_bytes()[0]; size])).collect();
    let read = streams(&compound::write(b"\x84\x10\x0c\0\0\0\0\0\xc0\0\0\0\0\0\0\x46", &given));
    assert_eq!(read, given.into_iter().collect());
}

#[test]
fn a_msi_command_names_a_windows_package() {
    assert_eq!(parsed("package shop.exe --msi"), Ok(Command::Msi { program: "shop.exe".into(), config: "app.json".into(), out: "dist".into() }));
    assert_eq!(parsed("package --msi --config a --out o shop.exe"), Ok(Command::Msi { program: "shop.exe".into(), config: "a".into(), out: "o".into() }));
    let refused = |line: &str| parsed(line).unwrap_err();
    assert_eq!(refused("package a --msi --msi"), "--msi given twice");
    assert_eq!(refused("package a --deb --msi"), "--deb and --msi make two packages: ask for one at a time");
    assert!(refused("package a --msi --dmg").starts_with("--msi makes a Linux or Windows package"));
    assert!(refused("package a --sign Me --msi").starts_with("--msi makes a Linux or Windows package"));
    assert_eq!(refused("package --msi"), "package needs the built program");
}

#[test]
fn a_msi_is_a_database_that_says_what_to_install() {
    let made = build(&config(), "shop.exe", &exe(X64), Some(&picture(128)), &[file("deep/prices.txt", "tea 3", false)]).unwrap();
    assert_eq!(made.name, "Tea-1.4-x64.msi");
    let msi = Opened::read(&made.bytes);
    let (product, family) = (msi.property("ProductCode"), msi.property("UpgradeCode"));
    assert_eq!(msi.page, 0);
    assert_eq!(msi.rows("Property"), [
        "ALLUSERS;1", "ARPCOMMENTS;Sells tea", "ARPNOMODIFY;1", "ARPPRODUCTICON;app.ico", "INSTALLLEVEL;1", "Manufacturer;Shop",
        &format!("ProductCode;{product}"), "ProductLanguage;1033", "ProductName;Tea", "ProductVersion;1.4", "REINSTALLMODE;amus",
        "SecureCustomProperties;INSTALLDIR;NEWER;OLDER", &format!("UpgradeCode;{family}"),
    ]);
    assert_eq!(msi.rows("Directory"), [
        "INSTALLDIR;ProgramFiles64Folder;D0|Tea", "ProgramFiles64Folder;TARGETDIR;.", "ProgramMenuFolder;TARGETDIR;.", "TARGETDIR;;SourceDir",
        "d1;INSTALLDIR;D1|bin", "d2;INSTALLDIR;D2|Resources", "d3;d2;D3|deep",
    ]);
    let components: Vec<&str> = msi.tables["Component"].iter().map(|row| &row[1][..]).collect();
    assert_eq!(msi.rows("Component"), [format!("c0;{};d1;256;;f0", components[0]), format!("c1;{};d3;256;;f1", components[1])]);
    assert_eq!(msi.rows("Feature"), ["App;;Tea;;1;1;INSTALLDIR;0"]);
    assert_eq!(msi.rows("FeatureComponents"), ["App;c0", "App;c1"]);
    assert_eq!(msi.rows("File"), ["f0;c0;F0|shop.exe;1500;;;512;1", "f1;c1;F1|prices.txt;5;;;512;2"]);
    assert_eq!(msi.rows("Media"), ["1;2;;#app.cab;;"]);
    assert_eq!(msi.rows("Shortcut"), ["App;ProgramMenuFolder;S0|Tea;c0;[#f0];;Sells tea;;app.ico;;;d1"]);
    // Up to this version, with it and without; then after it, only to look.
    assert_eq!(msi.rows("Upgrade"), [format!("{family};0;1.4;;768;;OLDER"), format!("{family};1.4;;;2;;NEWER")]);
    assert_eq!(msi.rows("LaunchCondition"), ["Installed OR NOT NEWER;A newer version of [ProductName] is already installed."]);
    assert_eq!(msi.rows("Icon"), ["app.ico;(stream)"]);
    assert_eq!(msi.streams["Icon.app.ico"], ico(&picture(128)).unwrap());
    let steps = |table: &str| {
        let mut rows: Vec<(i32, &str)> = msi.tables[table].iter().map(|row| (row[2].parse().unwrap(), &row[0][..])).collect();
        rows.sort();
        rows.into_iter().map(|(_, step)| step.to_string()).collect::<Vec<_>>().join(" ")
    };
    let first = "FindRelatedProducts LaunchConditions ValidateProductID CostInitialize FileCost CostFinalize";
    assert_eq!(steps("InstallUISequence"), format!("{first} ExecuteAction"));
    assert_eq!(steps("InstallExecuteSequence"), format!(
        "{first} InstallValidate InstallInitialize RemoveExistingProducts ProcessComponents UnpublishFeatures RemoveShortcuts RemoveFiles \
        InstallFiles CreateShortcuts RegisterUser RegisterProduct PublishFeatures PublishProduct InstallFinalize"
    ));
    let streams: Vec<&str> = msi.streams.keys().map(String::as_str).collect();
    assert_eq!(streams, ["\u{5}SummaryInformation", "Icon.app.ico", "app.cab"]);

    // Without an icon and a description nothing names them.
    let plain = build(&Config { description: None, ..config() }, "shop.exe", &exe(X64), None, &[]).unwrap();
    let msi = Opened::read(&plain.bytes);
    assert_eq!((msi.property("ARPPRODUCTICON"), msi.property("ARPCOMMENTS")), ("", ""));
    assert_eq!((msi.rows("Shortcut"), msi.tables.get("Icon")), (vec!["App;ProgramMenuFolder;S0|Tea;c0;[#f0];;;;;;;d1".to_string()], None));
}

#[test]
fn a_msi_holds_each_file_in_its_place() {
    let long = format!("{}/{}.txt", "a".repeat(100), "b".repeat(80));
    let msi = Opened::read(&shop(&[file("run.txt", "!", false), file(&long, "x", false), file("A-b/z", "", false), file("a-B/y", "yy", false)]).bytes);
    let home = "ProgramFiles64Folder/Tea";
    // Windows doesn't tell capitals from small letters: the first folder's name is used for both.
    assert_eq!(msi.files(), [
        (format!("{home}/Resources/A-b/y"), b"yy".to_vec()),
        (format!("{home}/Resources/A-b/z"), Vec::new()),
        (format!("{home}/Resources/{long}"), b"x".to_vec()),
        (format!("{home}/Resources/run.txt"), b"!".to_vec()),
        (format!("{home}/bin/shop.exe"), exe(X64)),
    ]);
    assert_eq!(msi.rows("Directory").len(), 3 + 5);
}

#[test]
fn a_msi_says_which_computers_it_is_for() {
    for (machine, name, programs, attribute, template, installer) in [
        (X64, "x64", "ProgramFiles64Folder", "256", "x64;1033", 200),
        (0xaa64, "arm64", "ProgramFiles64Folder", "256", "Arm64;1033", 500),
        (0x014c, "x86", "ProgramFilesFolder", "0", "Intel;1033", 200),
    ] {
        let made = build(&config(), "SHOP.EXE", &exe(machine), None, &[]).unwrap();
        assert_eq!(made.name, format!("Tea-1.4-{name}.msi"));
        let msi = Opened::read(&made.bytes);
        assert_eq!(msi.files(), [(format!("{programs}/Tea/bin/SHOP.EXE"), exe(machine))]);
        assert_eq!(msi.tables["Component"][0][3], attribute);
        let summary = summary(&msi);
        assert_eq!((&summary[&7], &summary[&14]), (&template.to_string(), &format!("{installer}")));
    }
}

/// What the package says of itself, by number.
fn summary(msi: &Opened) -> BTreeMap<u32, String> {
    let bytes = &msi.streams["\u{5}SummaryInformation"];
    assert_eq!((short(bytes, 0), long(bytes, 24), long(bytes, 44)), (0xfffe, 1, 48));
    assert_eq!(&bytes[28..44], b"\xe0\x85\x9f\xf2\xf9\x4f\x68\x10\xab\x91\x08\0\x2b\x27\xb3\xd9");
    let section = &bytes[48..];
    assert_eq!(long(section, 0) as usize, section.len());
    let value = |at: usize| match long(section, at) {
        2 => (short(section, at + 4) as i16).to_string(),
        3 => long(section, at + 4).to_string(),
        30 => {
            let (text, end) = section[at + 8..][..long(section, at + 4) as usize].split_at(long(section, at + 4) as usize - 1);
            assert_eq!(end, [0]);
            String::from_utf8(text.to_vec()).unwrap()
        }
        64 => (u64::from(long(section, at + 4)) | u64::from(long(section, at + 8)) << 32).to_string(),
        kind => panic!("a value of kind {kind}"),
    };
    let out: BTreeMap<u32, String> = (0..long(section, 4) as usize).map(|n| (long(section, 8 + n * 8), value(long(section, 12 + n * 8) as usize))).collect();
    assert_eq!(out.len(), long(section, 4) as usize);
    out
}

#[test]
fn a_msi_says_what_it_is() {
    let msi = Opened::read(&shop(&[]).bytes);
    let mut said = summary(&msi);
    let package = said.remove(&9).unwrap();
    assert!(package != msi.property("ProductCode") && package.len() == 38, "{package}");
    // 1 January 2000, in tenths of a microsecond since the year 1601.
    let day = "125911584000000000";
    let expected = [
        (1, "1252"), (2, "Installation Database"), (3, "Tea"), (4, "Shop"), (5, "Installer"), (6, "(c) 2026 A"), (7, "x64;1033"), (12, day), (13, day), (14, "200"), (15, "2"),
        (18, "app package"), (19, "2"),
    ];
    assert_eq!(said.iter().map(|(&id, value)| (id, &value[..])).collect::<Vec<_>>(), expected);
}

#[test]
fn letters_outside_ascii_are_kept() {
    let config = Config { name: "Té 茶".into(), copyright: Some("© 2026 A".into()), ..config() };
    let made = build(&config, "shop.exe", &exe(X64), None, &[file("價/tee.txt", "3", false)]).unwrap();
    assert_eq!(made.name, "Té 茶-1.4-x64.msi");
    let msi = Opened::read(&made.bytes);
    assert_eq!((msi.page, msi.property("ProductName")), (65001, "Té 茶"));
    assert_eq!(msi.files()[0].0, "ProgramFiles64Folder/Té 茶/Resources/價/tee.txt");
    let said = summary(&msi);
    // 65001 in 16 bits with a sign.
    assert_eq!((&said[&1][..], &said[&3][..], &said[&6][..]), ("-535", "Té 茶", "© 2026 A"));
}

#[test]
fn a_msi_is_known_by_what_is_in_it() {
    let codes = |config: &Config, machine: u16, price: &str| {
        let made = build(config, "shop.exe", &exe(machine), None, &[file("prices.txt", price, false)]).unwrap();
        let msi = Opened::read(&made.bytes);
        let components: Vec<String> = msi.tables["Component"].iter().map(|row| row[1].clone()).collect();
        for code in components.iter().map(String::as_str).chain([msi.property("ProductCode"), msi.property("UpgradeCode")]) {
            let parts: Vec<usize> = code.strip_prefix('{').and_then(|c| c.strip_suffix('}')).unwrap().split('-').map(str::len).collect();
            assert!(parts == [8, 4, 4, 4, 12] && code.chars().all(|c| "{-}0123456789ABCDEF".contains(c)), "{code}");
            // The version and the variant of the identifier.
            assert!(code[15..].starts_with('8') && matches!(code.as_bytes()[20], b'8' | b'9' | b'A' | b'B'), "{code}");
        }
        assert_eq!(components.iter().collect::<HashSet<_>>().len(), 2);
        (msi.property("ProductCode").to_string(), summary(&msi)[&9].clone(), msi.property("UpgradeCode").to_string(), components)
    };
    let first = codes(&config(), X64, "3");
    assert_eq!(codes(&config(), X64, "3"), first);
    // Another build is another product of the same family, with the same files.
    let next = codes(&config(), X64, "4");
    assert!(next.0 != first.0 && next.1 != first.1 && next.2 == first.2 && next.3 == first.3);
    let version = codes(&Config { version: "1.5".into(), ..config() }, X64, "3");
    assert!(version.0 != first.0 && version.2 == first.2 && version.3 == first.3);
    // One for another processor goes elsewhere, and replaces this one too.
    let arm = codes(&config(), 0xaa64, "3");
    assert!(arm.0 != first.0 && arm.2 == first.2 && arm.3 != first.3);
    let other = codes(&Config { id: "com.example.other".into(), ..config() }, X64, "3");
    assert!(other.0 != first.0 && other.2 != first.2 && other.3 != first.3);
    let same = codes(&Config { id: "COM.example.Shop".into(), ..config() }, X64, "3");
    assert_eq!(same.2, first.2, "an id differs only by its letters, not by their case");
}

#[test]
fn a_msi_is_refused_with_the_reason() {
    let fault = |config: &Config, program: &str, bytes: &[u8], files: &[crate::deb::File]| build(config, program, bytes, None, files).unwrap_err();
    let changed = |change: fn(&mut Config)| {
        let mut config = config();
        change(&mut config);
        fault(&config, "shop.exe", &exe(X64), &[])
    };
    assert_eq!(changed(|c| c.maintainer = None), "maintainer: missing, and a .msi needs it");
    assert!(changed(|c| c.maintainer = Some(format!("{} <a@b.c>", "é".repeat(256)))).starts_with("maintainer: more than 255"));
    assert!(changed(|c| c.description = Some("é".repeat(256))).starts_with("description: more than 255"));
    assert!(changed(|c| c.version = "256.1".into()).starts_with("version: \"256.1\""));
    assert!(changed(|c| c.version = "1.256.1".into()).starts_with("version: "));
    for name in ["Tea: green", "Tea.", "con"] {
        let config = Config { name: name.into(), ..config() };
        assert!(fault(&config, "shop.exe", &exe(X64), &[]).starts_with("name: "), "{name:?}");
    }
    assert!(build(&Config { version: "255.255.65535".into(), ..config() }, "shop.exe", &exe(X64), None, &[]).is_ok());

    let config = config();
    assert!(fault(&config, "shop", &exe(X64), &[]).contains("has to end in .exe"));
    assert!(fault(&config, "shop.exe", &super::deb::elf(62), &[]).starts_with("not a program for Windows"));
    let with = |files: &[crate::deb::File]| fault(&config, "shop.exe", &exe(X64), files);
    for path in ["../x", "a//b", "a\\b", "nul.txt", "a:b", "a /b", ""] {
        assert!(with(&[file(path, "", false)]).contains("not a path Windows can hold"), "{path:?}");
    }
    assert!(with(&[file("a.txt", "", false), file("A.TXT", "", false)]).contains("given twice"));
    for (one, two) in [("a", "A/b"), ("a-b", "A-B/c"), ("b/C/d", "B/c")] {
        for files in [[file(one, "", false), file(two, "", false)], [file(two, "", false), file(one, "", false)]] {
            assert!(with(&files).contains("both a file and a folder"), "{one} and {two}");
        }
    }
    // "C:\Program Files (x86)\Tea\Resources\" has 37 characters, and 259 is the most.
    let path = format!("{}/{}", "é".repeat(111), "b".repeat(110));
    assert!(build(&config, "shop.exe", &exe(X64), None, &[file(&path, "", false)]).is_ok());
    assert!(with(&[file(&format!("{path}b"), "", false)]).contains("more than 259 characters"));
    let many: Vec<_> = (0..16_500).map(|n| file(&n.to_string(), "", false)).collect();
    assert!(with(&many).contains("more files than a .msi can hold"));
}

#[test]
fn the_processor_of_a_windows_program_is_read_from_it() {
    assert_eq!(processor(&exe(0xaa64)).unwrap().name, "arm64");
    assert!(processor(&exe(0x01c4)).unwrap_err().contains("0x01c4"));
    let mut far = exe(X64);
    far[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut other = exe(X64);
    other[128] = b'N';
    let mut start = exe(X64);
    start[0] = b'Z';
    for bytes in [&far[..], &other, &start, &exe(X64)[..133], b"MZ", b""] {
        assert!(processor(bytes).unwrap_err().starts_with("not a program for Windows"));
    }
}

#[test]
fn a_name_is_one_that_windows_takes() {
    for name in ["a", "a.txt", ".hidden", "Té 茶", "console", "com", "com10", "nul-1", "a b", "[x]", "a;b"] {
        assert!(valid_name(name), "{name:?} was refused");
    }
    for name in ["", ".", "..", "a.", "a ", "a/b", "a\\b", "a:b", "a*", "a?", "a\"b", "<a", "a>", "a|b", "a\tb", "CON", "nul.txt", "aux .c", "Com1", "lpt9.x", "COM²", "conin$"] {
        assert!(!valid_name(name), "{name:?} was taken");
    }
}

#[test]
fn an_icon_has_the_sizes_that_windows_shows() {
    for (side, largest) in [(1024, 0), (256, 0), (128, 128)] {
        let icon = ico(&picture(side)).unwrap();
        assert_eq!([0, 2, 4].map(|at| short(&icon, at)), [0, 1, 4]);
        let mut from = 6 + 4 * 16;
        for (n, expected) in [largest, 48, 32, 16].into_iter().enumerate() {
            let entry = &icon[6 + n * 16..][..16];
            assert_eq!(entry[..8], [expected, expected, 0, 0, 1, 0, 32, 0]);
            assert_eq!(long(entry, 12) as usize, from);
            let image = &icon[from..from + long(entry, 8) as usize];
            from += image.len();
            if n == 0 {
                assert_eq!(image::png::decode(image).unwrap().width(), side.min(256));
                continue;
            }
            let size = expected as usize;
            assert_eq!(longs(&image[..40]), [40, size as u32, size as u32 * 2, 0x20_0001, 0, 0, 0, 0, 0, 0]);
            let mask = size.div_ceil(32) * 4 * size;
            assert_eq!(image.len(), 40 + size * size * 4 + mask);
            assert!(image[image.len() - mask..].iter().all(|&b| b == 0));
            // The last row comes first, and blue before green and red.
            assert_eq!(image[40..44], [255, 0, 0, 128]);
            let top = &image[40 + (size - 1) * size * 4..][..4];
            assert!(top[2] > 0 && top[3] > 128, "the red row is not at the top: {top:?}");
        }
        assert_eq!(from, icon.len());
    }
    assert!(ico(b"no picture").unwrap_err().starts_with("not a PNG"));
    assert!(ico(&picture(64)).unwrap_err().starts_with("64 by 64"));
    let wide = image::png::encode(&image::Image::new(256, 128, vec![0; 256 * 128 * 4]).unwrap());
    assert!(ico(&wide).unwrap_err().starts_with("256 by 128"));
    assert!(build(&config(), "shop.exe", &exe(X64), Some(b"no"), &[]).unwrap_err().starts_with("icon: not a PNG"));
}

#[test]
fn a_large_msi_is_whole() {
    // Bytes that can't be made smaller, so that the file's table needs more
    // sectors than its header can name.
    let mut state = 1u32;
    let bytes: Vec<u8> = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    }).take(8 << 20).collect();
    let made = shop(&[crate::deb::File { path: "large".into(), bytes: bytes.clone(), runs: false }, file("z", "last", false)]);
    assert!(long(&made.bytes, 72) > 0, "the header names every sector");
    let files = Opened::read(&made.bytes).files();
    assert!(files[0] == ("ProgramFiles64Folder/Tea/Resources/large".to_string(), bytes), "the large file came back changed");
    assert_eq!((&files[1].1[..], &files[2].1), (&b"last"[..], &exe(X64)));
}

#[test]
fn a_stream_is_named_as_the_database_does() {
    assert_eq!(table_name("_StringData"), "\u{4840}\u{3f3f}\u{4577}\u{446c}\u{3b6a}\u{45e4}\u{4824}");
    assert_eq!(table_name("_StringPool"), "\u{4840}\u{3f3f}\u{4577}\u{446c}\u{3e6a}\u{44b2}\u{482f}");
    assert_eq!(letters(&stream_name("Icon.app.ico")), "Icon.app.ico");
}

#[test]
fn a_block_of_a_cabinet_has_a_checksum() {
    assert_eq!(cabinet::checksum(&[1, 2, 3, 4], 0), 0x0403_0201);
    // Three bytes are left over: the first of them is the highest.
    assert_eq!(cabinet::checksum(&[1, 2, 3, 4, 5, 6, 7], 0), 0x0403_0201 ^ 0x0005_0607);
    assert_eq!(cabinet::checksum(&[9], 0x100), 0x109);
}

#[test]
fn making_a_msi_again_gives_the_same_bytes_and_a_failure_leaves_it() {
    let dir = settings("msi-again");
    fs::write(dir.join("i.png"), picture(512)).unwrap();
    fs::write(dir.join("shop.exe"), exe(X64)).unwrap();
    let (config, out, program) = (dir.join("app.json"), dir.join("out"), dir.join("shop.exe"));
    let place = run::msi(&program, &config, &out).unwrap();
    assert_eq!(place, out.join("My Shop-1.0-x64.msi"));
    let first = fs::read(&place).unwrap();
    let files = Opened::read(&first).files();
    assert_eq!(files[0], ("ProgramFiles64Folder/My Shop/Resources/deep/prices.txt".to_string(), b"tea 3".to_vec()));
    assert_eq!(files.len(), 2);
    run::msi(&program, &config, &out).unwrap();
    assert!(fs::read(&place).unwrap() == first, "the same input gave other bytes");
    fs::write(dir.join("i.png"), "no picture").unwrap();
    assert!(run::msi(&program, &config, &out).unwrap_err().contains("not a PNG"));
    assert!(fs::read(&place).unwrap() == first, "a failure touched the package");
    assert_eq!(names(&out), ["My Shop-1.0-x64.msi"], "something was left beside the package");
}
