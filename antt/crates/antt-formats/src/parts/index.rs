// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The index of a part. It follows from the clusters and from the table that the part shows, and each entry is read where it lies.

use super::{Lying, go_through_rests, reading};
use crate::bytes::{Reader, put_uint};
use crate::directory::{Entry, Kind};
use crate::hash::Digest;
use crate::head::Stated;
use crate::made::{Made, made_for, made_last, symbol_members};
use serde_json::Value;

const MAGIC: &[u8] = b"APX1";

/// The tables, in their order. Those whose entries say where something begins end with one more entry, which says where the last ends.
#[derive(Clone, Copy)]
pub enum Of {
    /// where it begins in the body (8 bytes), its checksum (8), how many items and how many shelved rows stand before it, where its links begin, its key's place in `Names` with its [`Holds`], and half of its SHA-256 (16)
    Clusters,
    /// where the text begins, the cluster, the shelved row that stands for the item or [`NONE`], and `super::Rests::whole`; sorted by the texts, which lack the module's name. A cluster with no item stands under its key.
    Names,
    /// of a shelved row: its item's place in `Names`, and its marks
    Rows,
    /// the module's place in `Modules`, where the rest of the name begins, and the hash; sorted
    List,
    Modules,
    /// the clusters that enter at the opening
    Opening,
    /// of each cluster: how many clusters enter with it, those, and the entries of the list that it needs
    Links,
    Texts,
    /// the shown table, less the rows that stay on the shelf
    Table,
}

pub const WIDTHS: [usize; 9] = [48, 44, 8, 40, 4, 4, 1, 1, 1];

pub const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    /// items that enter at the opening
    Types,
    Definition,
    Record,
    RowsAlone,
}

pub const RECORD: u32 = 1;

pub const FIELD: u32 = 2;

pub const SEALED: u32 = 4;

pub const PATTERN: u32 = 8;

pub const INSTANCE: u32 = 16;

/// the table has a row for it, under its own name
pub const SHOWN: u32 = 32;

pub const UNFOLDS: u32 = 64;

/// from this bit on: how many levels the `module` line above it has
pub const LEVELS_AT: u32 = 8;

/// Half of the SHA-256 of `bytes`.
fn hash(bytes: &[u8]) -> [u64; 2] {
    let all = crate::hash::Sha256::digest(bytes).0;
    [0, 1].map(|at| u64::from_le_bytes(all.as_chunks().0[at]))
}

pub(super) fn sum(bytes: &[u8]) -> u64 {
    let mut sum = crate::checksum::Xxh64::new();
    sum.update(bytes);
    sum.finish()
}

/// The marks of a row, as far as the row itself tells them.
pub fn marks_of(row: &Value) -> Result<u32, String> {
    let marks = [
        (row["kind"] == "record", RECORD),
        (row["kind"].get("field").is_some(), FIELD),
        (
            row["kernel"].get("sealed").is_some() || row["kind"] == "bundle",
            SEALED,
        ),
        (row["pattern"] == true, PATTERN),
        (row["instance"] == true, INSTANCE),
    ];
    // (`ModuleId::OF_THE_LINE` is `u32::MAX`)
    let line = Some(&row["module"][0]).filter(|it| it[0] == u32::MAX);
    let levels = match line.and_then(|it| it.get(1)) {
        None | Some(Value::Null) => 0u32,
        Some(v) => {
            let raw = v
                .as_u64()
                .ok_or_else(|| "module level count in row marks is not an integer".to_string())?;
            let max_levels = u64::from(u32::MAX >> LEVELS_AT);
            if raw > max_levels {
                return Err(format!(
                    "module level count {raw} exceeds {}-bit row marks field",
                    32 - LEVELS_AT
                ));
            }
            raw as u32
        }
    };
    Ok(marks.iter().filter(|it| it.0).map(|it| it.1).sum::<u32>() | (levels << LEVELS_AT))
}

/// The index of a part of `module`. `clusters` stand in their order from the byte `begins` of the body on; `table` is the interface line.
///
/// A part does not tell the top-level groups of its module. So the links go by names: what antt made for a declaration enters with the declaration, a symbol with the
/// definitions that unfold under it, and a shared motive or case with all that mentions it, as the functions of a `mutual` block do.
pub fn index_of(
    module: &str,
    (clusters, mut begins): (&[Lying<'_>], usize),
    table: &[u8],
) -> Result<Vec<u8>, String> {
    fn behind<'n>(module: &str, name: &'n str) -> &'n str {
        let rest = name
            .strip_prefix(module)
            .and_then(|it| it.strip_prefix('.'));
        rest.unwrap_or(name)
    }
    let (mut names, mut list, mut holds) = (Vec::new(), Vec::new(), Vec::new());
    for (c, k) in clusters.iter().zip(0u32..) {
        let had = names.len();
        let own = |name, it: super::Rests| names.push((name, k, NONE, it.whole));
        go_through_rests(&mut reading(c.lists), own, |of, name, whole| {
            list.push((of, name, whole))
        })?;
        let items = names.len() - had;
        holds.push(match (items, c.by_need) {
            (0, _) => (0, Holds::RowsAlone),
            (_, None) => (items, Holds::Types),
            _ if c.record => (items, Holds::Record),
            _ => (items, Holds::Definition),
        });
        if items == 0 {
            names.push((c.key, k, NONE, Digest([0; 32])));
        }
    }
    names.sort_by_key(|it| it.0);
    list.sort_unstable();
    list.dedup();
    let twice = (names.windows(2)).position(|it| it[0].0 == it[1].0 && it[0].3 != it[1].3);
    // (of two under one name, the later)
    let place = |names: &[(&str, u32, u32, Digest)], name: &str| {
        let at = names.partition_point(|it| it.0 <= name).checked_sub(1)?;
        (names[at].0 == name).then_some(at)
    };
    let number = |name| place(&names, behind(module, name)).map(|at| names[at].1);
    let (mut here, mut made) = (vec![Vec::new(); clusters.len()], Vec::new());
    for (c, k) in clusters.iter().zip(0u32..) {
        // (rows need rows, and all of those enter)
        if holds[k as usize].0 == 0 {
            continue;
        }
        for need in c.needs()? {
            let lacks = || format!("{} needs {need}, which does not stand before it", c.key);
            let j = number(need).filter(|j| *j < k).ok_or_else(lacks)?;
            here[k as usize].push(j);
            if matches!(made_last(need), Some(Made::Shared(_))) {
                here[j as usize].push(k);
            }
        }
        let members = symbol_members(c.key);
        let members = (members.iter()).filter_map(|it| place(&names, behind(module, it)));
        here[k as usize].extend(members.map(|at| names[at].1));
        if made_for(c.key) != c.key {
            made.push((made_for(c.key), k));
        }
    }
    made.sort_unstable();
    for group in made.chunk_by(|a, b| a.0 == b.0) {
        let all = (group.iter().map(|it| it.1)).chain(number(group[0].0));
        let last = all.clone().next_back().expect("a chunk is not empty");
        all.fold(last, |before, k| {
            here[before as usize].push(k);
            k
        });
    }
    let mut out: [Vec<u8>; 9] = Default::default();
    let put = |out: &mut [Vec<u8>; 9], of: Of, words: &[usize]| {
        for word in words {
            out[of as usize].extend((*word as u32).to_le_bytes());
        }
    };
    let (mut rows, mut items) = (Vec::new(), 0);
    for (k, c) in clusters.iter().enumerate() {
        let key = place(&names, behind(module, c.key)).filter(|at| names[*at].1 as usize == k);
        let key =
            key.ok_or_else(|| format!("what it holds under the name {} has no such item", c.key))?;
        out[0].extend((begins as u64).to_le_bytes());
        out[0].extend(sum(c.all).to_le_bytes());
        let links = out[Of::Links as usize].len();
        let words = [items, rows.len(), links, key << 2 | holds[k].1 as usize];
        put(&mut out, Of::Clusters, &words);
        out[0].extend(hash(c.all).map(u64::to_le_bytes).as_flattened());
        (begins, items) = (begins + c.all.len(), items + holds[k].0);
        let links = &mut out[Of::Links as usize];
        put_uint(links, here[k].len() as u64);
        (here[k].iter()).for_each(|j| put_uint(links, u64::from(*j)));
        go_through_rests(
            &mut reading(c.lists),
            |_, _| {},
            |of, name, _| {
                // (under no module's name: a further sort of a declaration that is listed by its first)
                if !of.is_empty() {
                    let at = list.partition_point(|it| (it.0, it.1) < (of, name));
                    put_uint(links, at as u64);
                }
            },
        )?;
        if let Holds::Types | Holds::RowsAlone = holds[k].1 {
            put(&mut out, Of::Opening, &[k]);
            continue;
        }
        let its = c.rows(false)?.unwrap_or_default();
        for row in its["globals"].as_array().into_iter().flatten() {
            let name = row["name"].as_str().unwrap_or_default();
            let at = place(&names, name).filter(|at| names[*at].1 as usize == k);
            let at = at.filter(|at| names[*at].2 == NONE).ok_or_else(|| {
                format!(
                    "the row `{name}` stands for no item that goes with {}",
                    c.key
                )
            })?;
            names[at].2 = rows.len() as u32;
            rows.push((at, marks_of(row)?));
        }
    }
    out[0].extend([begins as u64, 0].map(u64::to_le_bytes).as_flattened());
    let words = [items, rows.len(), out[Of::Links as usize].len(), 0];
    put(&mut out, Of::Clusters, &words);
    out[0].extend([0; 16]);
    let mut table: Value =
        serde_json::from_slice(table).map_err(|_| "its interface line does not parse")?;
    let mut shown = 0;
    if let Some(uses) = table.get_mut("uses").and_then(Value::as_array_mut) {
        let alike = |a: &Value, b: &Value| a["spelling"] == b["spelling"];
        let alone = (uses.chunk_by(alike)).flat_map(|all| all.iter().map(|_| all.len() == 1));
        let mut alone = Vec::from_iter(alone).into_iter();
        uses.retain(|it| {
            let spelling = it["spelling"].as_str().unwrap_or_default();
            // (a named block's row goes by its item's name)
            let bare = crate::rows::at_the_blank(spelling).map_or(spelling, |it| it.1);
            let name = &*spelling.replace(' ', ".");
            let plain = alone.next() == Some(true)
                && (it["of"].as_str()).is_some_and(|of| of != name && behind(module, of) == name)
                && !(bare.contains(['@', '.']) || crate::atoms::has_a_hole(bare))
                && (it["pub"] == true && it["fixity"].is_null() && it.get("at").is_none())
                // ([`crate::rows::Use::home`]: in a joined part, an item of an older version may have the name of a set)
                && it["home"] == 4 * module.len();
            let row = place(&names, name).filter(|_| plain);
            let Some((row, unfolds)) = (row.and_then(|at| rows.get_mut(names[at].2 as usize)))
                .zip(it["unfoldable"].as_bool())
            else {
                return true;
            };
            row.1 |= SHOWN | if unfolds { UNFOLDS } else { 0 };
            shown += 1;
            false
        });
    }
    out[Of::Table as usize] = table.to_string().into_bytes();
    let text = |out: &mut [Vec<u8>; 9], text: &str| {
        let texts = &mut out[Of::Texts as usize];
        texts.extend(text.as_bytes());
        texts.len() - text.len()
    };
    for &(name, k, row, whole) in names.iter().chain([&("", 0, NONE, Digest([0; 32]))]) {
        let at = text(&mut out, name);
        put(&mut out, Of::Names, &[at, k as usize, row as usize]);
        out[Of::Names as usize].extend(whole.0);
    }
    for (name, marks) in rows {
        put(&mut out, Of::Rows, &[name, marks as usize]);
    }
    let modules = Vec::from_iter(list.chunk_by(|a, b| a.0 == b.0));
    let entries =
        (modules.iter().enumerate()).flat_map(|(m, its)| its.iter().map(move |it| (m, it)));
    for (m, &(_, name, whole)) in entries.chain([(0, &("", "", Digest([0; 32])))]) {
        let at = text(&mut out, name);
        put(&mut out, Of::List, &[m, at]);
        out[Of::List as usize].extend(whole.0);
    }
    for of in modules.iter().map(|its| its[0].0).chain([""]) {
        let at = text(&mut out, of);
        put(&mut out, Of::Modules, &[at]);
    }
    if names.len() >= 1 << 30 || out.iter().any(|it| it.len() > NONE as usize) {
        return Err("it is too large: divide the module".into());
    }
    let mut all = MAGIC.to_vec();
    let words = [shown, twice.map_or(NONE, |at| at as u32)];
    let words = words
        .into_iter()
        .chain(out.iter().map(|it| it.len() as u32));
    all.extend(words.flat_map(u32::to_le_bytes));
    out.iter().for_each(|it| all.extend(it));
    all.extend(sum(&all).to_le_bytes());
    Ok(all)
}

/// A part's index, where it lies.
#[derive(Clone, Copy)]
pub struct Index<'b> {
    pub module: &'b str,
    pub file: Held<'b>,
    pub at: Laid,
}

/// A part as it is held: its bytes, and the way to its clusters if those lack them.
#[derive(Clone, Copy)]
pub struct Held<'b>(pub &'b [u8], pub Option<&'b dyn Afar>);

/// The clusters of a part that are left in its file.
pub trait Afar: Sync {
    /// The bytes of the cluster `k`, which lie at this place among the clusters.
    fn cluster(&self, k: usize, at: std::ops::Range<usize>) -> Result<&[u8], String>;
    /// Of the file, and of the clusters.
    fn lengths(&self) -> (usize, usize);
}

impl<'b> Held<'b> {
    #[inline]
    pub fn bytes(self) -> &'b [u8] {
        self.0
    }
}

impl<'b, T: AsRef<[u8]> + ?Sized> From<&'b T> for Held<'b> {
    fn from(bytes: &'b T) -> Held<'b> {
        Held(bytes.as_ref(), None)
    }
}

/// How the index is laid out in the file.
#[derive(Clone, Copy)]
pub struct Laid {
    /// where the body begins, where the index does, where each table does, and where the last ends
    pub begins: [usize; 12],
    pub shown: u32,
    /// the place in `Names` of a name under which two items stand that rest on different things
    pub twice: u32,
}

#[inline]
pub fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*bytes[at..].first_chunk().expect("within its entry"))
}

const DAMAGED: &str = "damaged: the part's index is not as it was written";

impl<'b> Index<'b> {
    pub fn read(file: Held<'b>, header: &'b Stated) -> Result<Index<'b>, String> {
        let mut r = reading(header.directory_bytes(file.0));
        if r.take(4)? != MAGIC {
            return Err(DAMAGED.into());
        }
        let (words, mut begins) = (r.take(44)?, [header.body_start; 12]);
        begins[1] += header.kernel_items(file.0).len();
        begins[2] = begins[1] + r.pos;
        for k in 0..9 {
            begins[k + 3] = begins[k + 2] + r.take(word(words, 8 + 4 * k) as usize)?.len();
        }
        let (shown, twice) = (word(words, 0), word(words, 4));
        let at = Laid {
            begins,
            shown,
            twice,
        };
        let module = &header.module;
        Ok(Index { module, file, at })
    }

    #[inline]
    pub fn all(&self, of: Of) -> &'b [u8] {
        &self.file.0[self.at.begins[of as usize + 2]..self.at.begins[of as usize + 3]]
    }

    pub fn body(&self) -> &'b [u8] {
        &self.file.0[self.at.begins[0]..self.at.begins[1]]
    }

    /// The index, if it has its checksum and its shape: each number in an entry of fixed width points at something that is there.
    pub fn held(file: Held<'b>, header: &'b Stated) -> Result<Index<'b>, String> {
        let (it, all) = (Index::read(file, header)?, header.directory_bytes(file.0));
        let end = file.1.map_or(it.body().len(), |it| it.lengths().1);
        let summed = |(all, last): (&[u8], &[u8; 8])| sum(all).to_le_bytes() == *last;
        let whole = |(at, width): (&[usize], usize)| (at[1] - at[0]).is_multiple_of(width);
        let ended = [Of::Clusters, Of::Names, Of::List, Of::Modules];
        if !(all.split_last_chunk().is_some_and(summed)
            && it.at.begins[2..].windows(2).zip(WIDTHS).all(whole)
            && ended.iter().all(|of| it.entries(*of) > 0))
        {
            return Err(DAMAGED.into());
        }
        let texts = std::str::from_utf8(it.all(Of::Texts)).map_err(|_| DAMAGED)?;
        let column = |of: Of, at: usize| {
            let entries = it.all(of).chunks_exact(WIDTHS[of as usize]);
            entries.map(move |entry| word(entry, at) as usize)
        };
        let rises = |of, at, last| column(of, at).chain([last]).is_sorted();
        let below = |of, at, shift, bound| column(of, at).all(|n| n >> shift < bound);
        let cuts = |of, at| {
            rises(of, at, texts.len()) && column(of, at).all(|n| texts.is_char_boundary(n))
        };
        let [clusters, names, rows] = [Of::Clusters, Of::Names, Of::Rows].map(|of| it.entries(of));
        let shaped = ((0..clusters).map(|k| it.begins(k)).chain([end])).is_sorted()
            && rises(Of::Clusters, 20, rows)
            && rises(Of::Clusters, 24, it.all(Of::Links).len())
            && below(Of::Clusters, 28, 2, (names - 1).max(1))
            && (cuts(Of::Names, 0) && cuts(Of::List, 4) && cuts(Of::Modules, 0))
            && below(Of::Names, 4, 0, (clusters - 1).max(1))
            && column(Of::Names, 8).all(|row| row < rows || row == NONE as usize)
            && below(Of::Rows, 0, 0, names - 1)
            && below(Of::List, 0, 0, (it.entries(Of::Modules) - 1).max(1))
            && below(Of::Opening, 0, 0, clusters - 1)
            && (it.at.twice == NONE || (it.at.twice as usize) < names - 1);
        shaped.then_some(it).ok_or_else(|| DAMAGED.into())
    }

    /// Of a part that [`Index::held`] has taken.
    pub fn of(file: impl Into<Held<'b>>, header: &'b Stated) -> Index<'b> {
        Index::read(file.into(), header).expect("held when the part was read")
    }

    #[inline]
    pub fn entries(&self, of: Of) -> usize {
        self.all(of).len() / WIDTHS[of as usize]
    }

    #[inline]
    pub fn word(&self, of: Of, entry: usize, at: usize) -> usize {
        word(self.all(of), entry * WIDTHS[of as usize] + at) as usize
    }

    #[inline]
    pub fn hash(&self, of: Of, entry: usize) -> Digest {
        let upto = &self.all(of)[..(entry + 1) * WIDTHS[of as usize]];
        Digest(*upto.last_chunk().expect("within its entry"))
    }

    #[inline]
    pub fn bytes(&self, of: Of, entry: usize, at: usize) -> &'b [u8] {
        &self.all(Of::Texts)[self.word(of, entry, at)..self.word(of, entry + 1, at)]
    }

    #[inline]
    pub fn text(&self, of: Of, entry: usize, at: usize) -> &'b str {
        std::str::from_utf8(self.bytes(of, entry, at)).expect("held when the part was read")
    }

    #[inline]
    pub fn long(&self, k: usize, at: usize) -> u64 {
        let from = &self.all(Of::Clusters)[k * WIDTHS[0] + at..];
        u64::from_le_bytes(*from.first_chunk().expect("within its entry"))
    }

    #[inline]
    pub fn begins(&self, k: usize) -> usize {
        self.long(k, 0) as usize
    }

    pub fn table(&self) -> &'b [u8] {
        self.all(Of::Table)
    }

    #[inline]
    pub fn clusters(&self) -> usize {
        self.entries(Of::Clusters) - 1
    }

    #[inline]
    pub fn holds(&self, k: usize) -> Holds {
        use Holds::*;
        [Types, Definition, Record, RowsAlone][self.word(Of::Clusters, k, 28) & 3]
    }

    pub fn items_before(&self, k: usize) -> usize {
        self.word(Of::Clusters, k, 16)
    }

    pub fn rows_of(&self, k: usize) -> std::ops::Range<usize> {
        self.word(Of::Clusters, k, 20)..self.word(Of::Clusters, k + 1, 20)
    }

    /// The cluster `k`, if it has its checksum; or its hash, if it is read later than the index, from a file that may have been written anew.
    pub fn cluster(&self, k: usize) -> Result<Lying<'b>, String> {
        let at = self.begins(k)..self.begins(k + 1);
        let bytes = match self.file.1 {
            Some(afar) => afar.cluster(k, at)?,
            None => self.body().get(at).ok_or(DAMAGED)?,
        };
        let intact = match self.file.1 {
            Some(_) => hash(bytes) == [32, 40].map(|at| self.long(k, at)),
            None => sum(bytes) == self.long(k, 8),
        };
        match intact {
            true => Lying::read(&mut reading(bytes)),
            false => Err(format!(
                "damaged: what the part holds of {} is not as it was written",
                self.whole_name(self.word(Of::Clusters, k, 28) >> 2)
            )),
        }
    }

    pub fn at_opening(&self) -> impl Iterator<Item = usize> + use<'b> {
        let all = self.all(Of::Opening).as_chunks().0.iter();
        all.map(|it| u32::from_le_bytes(*it) as usize)
    }

    #[inline]
    pub fn names(&self) -> usize {
        self.entries(Of::Names) - 1
    }

    pub fn whole_name(&self, at: usize) -> String {
        let text = self.text(Of::Names, at, 0);
        match self.holds(self.word(Of::Names, at, 4)) {
            Holds::RowsAlone => text.to_string(),
            _ => [self.module, ".", text].concat(),
        }
    }

    /// The first place from `from` on whose name comes after `name`. Unless `from` is 0, it is looked for near there first.
    pub fn past(&self, name: &[u8], mut from: usize) -> usize {
        let (is_past, mut step) = (|at| self.bytes(Of::Names, at, 0) > name, 1);
        let mut to = if from == 0 { self.names() } else { from };
        while to < self.names() && !is_past(to) {
            (from, to, step) = (to + 1, to + step, 2 * step);
        }
        to = to.min(self.names());
        while from < to {
            let middle = from + (to - from) / 2;
            match is_past(middle) {
                true => to = middle,
                false => from = middle + 1,
            }
        }
        from
    }

    /// The place of `name`, which lacks the module's name. `near`: no name before that place comes after it. It is moved on, for whoever asks in the order of the names.
    pub fn place(&self, name: &[u8], near: &mut usize) -> Option<usize> {
        let past = self.past(name, *near);
        *near = past.saturating_sub(1);
        (past > 0 && self.bytes(Of::Names, *near, 0) == name).then_some(*near)
    }

    pub fn place_of(&self, whole: &str) -> Option<usize> {
        let rest = whole.strip_prefix(self.module)?.strip_prefix('.')?;
        self.place(rest.as_bytes(), &mut 0)
    }

    /// The cluster that holds the item `whole`.
    pub fn cluster_of(&self, whole: &str) -> Option<usize> {
        Some(self.word(Of::Names, self.place_of(whole)?, 4))
    }

    /// What the item `whole` is stated to rest on. `near`: as for [`Index::place`], if it is not 0.
    pub fn states(&self, whole: &str, near: &mut usize) -> Option<Digest> {
        let rest = whole.strip_prefix(self.module)?.strip_prefix('.')?;
        if *near > 0 && self.bytes(Of::Names, *near - 1, 0) > rest.as_bytes() {
            *near = 0;
        }
        Some(self.hash(Of::Names, self.place(rest.as_bytes(), near)?))
    }

    /// The items whose whole names begin with `begin`, and what each is stated to rest on.
    pub fn items(&self, begin: &str) -> impl Iterator<Item = (String, Digest)> {
        let rest = begin.get(self.module.len() + 1..).unwrap_or_default();
        (self.places_from(rest))
            .filter(|at| self.holds(self.word(Of::Names, *at, 4)) != Holds::RowsAlone)
            .map(|at| (self.whole_name(at), self.hash(Of::Names, at)))
    }

    /// Whether a row that stands for no item has a name that begins so.
    pub fn has_rows_alone(&self, begin: &str) -> bool {
        let key = format!("{}{begin}", super::ROWS_OF);
        self.places_from(&key).next().is_some()
    }

    fn places_from(&self, rest: &str) -> impl Iterator<Item = usize> {
        let first = self.past(rest.as_bytes(), 0).saturating_sub(1);
        (first..self.names())
            .skip_while(move |at| self.bytes(Of::Names, *at, 0) < rest.as_bytes())
            .take_while(move |at| self.bytes(Of::Names, *at, 0).starts_with(rest.as_bytes()))
    }

    /// Whatever the hashes, unlike [`Index::named_twice`].
    pub fn repeats_a_name(&self) -> bool {
        (1..self.names()).any(|at| self.bytes(Of::Names, at - 1, 0) == self.bytes(Of::Names, at, 0))
    }

    pub fn named_twice(&self) -> Option<String> {
        (self.at.twice != NONE).then(|| self.whole_name(self.at.twice as usize))
    }

    pub fn listed(&self, at: usize) -> (&'b str, &'b str, Digest) {
        let of = self.text(Of::Modules, self.word(Of::List, at, 0), 0);
        (of, self.text(Of::List, at, 4), self.hash(Of::List, at))
    }

    pub fn module_listed(&self, at: usize) -> &'b str {
        self.text(Of::Modules, self.word(Of::List, at, 0), 0)
    }

    /// The part's list: a module, what follows its name in the item's, and the hash (`super::Beneath`).
    pub fn list(&self) -> impl ExactSizeIterator<Item = (&'b str, &'b str, Digest)> {
        (0..self.entries(Of::List) - 1).map(|at| self.listed(at))
    }

    /// The module and the whole name of the entry `at` of the list.
    pub fn outside(&self, at: usize) -> (&'b str, String) {
        let (of, rest, _) = self.listed(at);
        (of, [of, rest].concat())
    }

    /// The cluster `k` as the entry of a directory.
    pub fn entry(&self, k: usize) -> Result<Entry, String> {
        let (here, outside) = self.links(k)?;
        Ok(Entry {
            begins: 0,
            name: self.key(k),
            kind: Kind::Definition(k as u32),
            here,
            outside,
            statement: None,
        })
    }

    /// What the cluster `k` needs: other clusters, and entries of the list.
    pub fn links(&self, k: usize) -> Result<(Vec<u32>, Vec<u32>), String> {
        let links = self.all(Of::Links);
        let mut r = Reader {
            bytes: &links[..self.word(Of::Clusters, k + 1, 24)],
            pos: self.word(Of::Clusters, k, 24),
        };
        let below = |r: &mut Reader<'_>, bound| match r.uint()? {
            n if n < bound as u64 => Ok(n as u32),
            _ => Err(DAMAGED.to_string()),
        };
        let here = (0..r.uint()?).map(|_| below(&mut r, self.clusters()));
        let (here, mut outside) = (here.collect::<Result<_, _>>()?, Vec::new());
        while r.pos < r.bytes.len() {
            outside.push(below(&mut r, self.list().len())?);
        }
        Ok((here, outside))
    }

    pub fn key(&self, k: usize) -> String {
        self.whole_name(self.word(Of::Clusters, k, 28) >> 2)
    }

    /// Each cluster of `other`, a part of the same module, with this one's under the same key, unless they have one hash. `None`: this one lacks a key.
    pub fn unlike(&self, other: &Index<'b>) -> Option<Vec<(usize, usize)>> {
        let (mut unlike, mut near) = (Vec::new(), 0);
        for at in 0..other.names() {
            let theirs = other.word(Of::Names, at, 4);
            if other.word(Of::Clusters, theirs, 28) >> 2 == at {
                let here = self.place(other.bytes(Of::Names, at, 0), &mut near)?;
                let ours = self.word(Of::Names, here, 4);
                (self.word(Of::Clusters, ours, 28) >> 2 == here).then_some(())?;
                if [32, 40].map(|at| self.long(ours, at))
                    != [32, 40].map(|at| other.long(theirs, at))
                {
                    unlike.push((ours, theirs));
                }
            }
        }
        Some(unlike)
    }

    /// The spellings of the table's rows that stay on the shelf.
    pub fn shown(self) -> impl Iterator<Item = &'b str> {
        (self.shown_in("", SHOWN)).map(move |place| self.text(Of::Names, place, 0))
    }

    /// The places of the names of those that have all these marks, in order: of the block whose path and a dot are `prefix`, or of none.
    pub fn shown_in(self, prefix: &str, marks: u32) -> impl Iterator<Item = usize> {
        let behind = move |at| self.bytes(Of::Names, at, 0).strip_prefix(prefix.as_bytes());
        let under = (self.past(prefix.as_bytes(), 0)..self.names())
            .map_while(move |at| Some((at, behind(at)?)));
        let marked =
            move |at| (self.row_at(at)).is_some_and(|row| self.marks(row) & marks == marks);
        (under.filter(move |(at, name)| marked(*at) && !name.contains(&b'.'))).map(|it| it.0)
    }

    #[inline]
    pub fn marks(&self, row: usize) -> u32 {
        self.word(Of::Rows, row, 4) as u32
    }

    #[inline]
    pub fn name_of(&self, row: usize) -> usize {
        self.word(Of::Rows, row, 0)
    }

    #[inline]
    pub fn row_at(&self, place: usize) -> Option<usize> {
        Some(self.word(Of::Names, place, 8)).filter(|row| *row != NONE as usize)
    }
}
