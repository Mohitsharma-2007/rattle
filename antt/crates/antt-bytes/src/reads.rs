// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What a check read of other modules, and what a module shows its readers: lists of one shape.

use crate::hash::Digest;
use crate::span::Span;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// What kind of thing a group's elaboration read of a name. Variants are declared in tag order,
/// which is also the derived `Ord` the recorder sorts a group's reads by — do not reorder them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum ReadKind {
    /// the name was resolved; the hash covers its interface record as the elaborator sees it
    /// (`antt_elab::incr::key::rhash`): kind, whether the kernel admitted it and with which type,
    /// level parameters, the implicit-argument skeleton (names, determinedness), a data
    /// type's constructors, a record's fields, a record FIELD's fixity. An operator definition's
    /// own fixity is not covered: it belongs to the declaring group and reaches importers
    /// through the export set.
    Scope,
    /// the kernel read the item's interface
    Iface,
    /// the kernel unfolded the item's body
    Body,
    /// a term printed into the group's REPORT (a note, a goal) mentions
    /// the constructor `name` ("<first sort> <constructor>", as the recorder names constructors);
    /// the hash covers the set of OTHER data declarations that declare a constructor of the same
    /// kernel name — what decides whether the printer writes it bare or by its sort, `X.c`
    /// (antt-terms print.rs `con_name`)
    ConShared,
    /// something asked whether a kernel item named exactly `name` exists (the rule that no binder
    /// prints as a global's exact name; the search for a free auxiliary name); the hash says
    /// whether one did ([`NAME_TAKEN`], [`NAME_FREE`])
    NameTaken,
    /// the display asked whether some kernel item's name begins `name.` — a module of that name,
    /// as its items carry it (the rule that no binder prints as a module's name: `Nat` beside
    /// `Nat.add`); the hash says whether one did ([`NAME_TAKEN`], [`NAME_FREE`]). Since format 4.
    ModuleNamed,
    /// conversion chose which of two definitions to unfold: the one of greater rank
    /// (`antt_terms::globals::Def::unfold_rank`), and of two of one rank the one admitted later. (The ranks of one
    /// module's definitions differ in their low 64 bits alone, which rise in the order of admission. The definitions of all the modules
    /// begun in one entry have one rank.) `name`: the definitions
    /// whose ranks it looked at, with a space between, least first: by rank, and within one rank in the order of
    /// admission. The read holds while they still stand in that order. The hash says nothing
    /// ([`NAME_TAKEN`]). A record has one. A cached file has one for each group and each other module of which the group
    /// looked at two or more definitions. (In the list of what a module SHOWS, `antt_elab::artifact::shows`, an entry
    /// of this kind has one definition's name, and for a hash its place among the module's definitions.)
    Standing,
    /// the display asked how the file's header lets something be written (`antt_text::show::Home::ways`):
    /// the item `name` of another module, an operator of the module's own, or any own item in a host's term, which a term printed into the group's REPORT mentions.
    /// The hash says what it was answered: by its own name and in no other way ([`NAME_TAKEN`]), whole ([`NAME_FREE`]), or else a hash of
    /// all the texts that stand for it, in their order, and of whether it can be used in operator form,
    /// with its fixity if so, and of the path for its whole name if its library is mounted at one. Where the display would have written the whole name, and so went on to ask whether a path
    /// leads from the file to the item's module, the hash is one of that hash and the second answer. Only a
    /// declaration group's record holds such reads. A module's cached file holds none: what its header brings follows from its own
    /// text and what it asked of the tables of the modules that it imports ([`ReadKind::Named`]).
    Brought,
    /// the display asked whether a `use` line of the file's header brings `name`, as a name or as what the names behind a qualifier begin
    /// with, so as to keep that spelling from a binder which nobody named, whether or not what is printed mentions the item; or another question to the header.
    /// `name` is made by `antt_elab::elab::OfTheHeader::read_of`. The hash is the answer ([`NAME_TAKEN`], [`NAME_FREE`]). Only a
    /// declaration group's record holds such reads. A module's cached file needs none: the answer follows from its own text and what it asked of the
    /// tables of the modules that it imports ([`ReadKind::Named`]). Since format 12.
    HeaderBrings,
    /// something asked a view of another module's TABLE for a spelling: the scope check, of what the text writes (an item of a `use`
    /// line, a step of a dotted name), or the display, of the own name of an item that a report prints. `name`: the view and the
    /// spelling (`antt_elab::artifact::named_read`); the module is the read's owner. The hash covers all that the view says of the
    /// spelling (`antt_elab::artifact::Spelled`), and is [`NAME_FREE`] where it says nothing: what was looked for and not found is
    /// asked again when the table has grown. Only a module's cached file holds such reads (format 32). A declaration group's record
    /// needs none: its key covers what its names resolved to, and a file is scope-checked afresh before its records are looked at.
    Named,
    /// A kernel item of the module mentions `name`, an item of another module. The hash is of the axioms that this item is or rests on
    /// (`antt_elab::session::hash_of_axioms`), and is [`NAME_FREE`] where there is none. It holds the file's list of what the module rests on.
    /// Only a module's cached file holds such reads (format 52): a declaration group's record keeps no such list.
    RestsOn,
    /// A look-up went through the definitions marked `instance` that are in scope. The hash is of their names, in their order. `name`: the number of the `module _` block in whose parameters it was made, or empty. Only a
    /// declaration group's record holds such a read: for a module's cached file the list follows from its own text and what it asked of the tables ([`ReadKind::Named`]). Since format 19.
    Instances,
    /// The display asked whether the project lets a path begin with `name`, a variable's: by a dependency or a mount. The hash says whether it does ([`NAME_TAKEN`], [`NAME_FREE`]). Only a
    /// declaration group's record holds such reads; a module's cached file has them on a line of its head. Since format 20.
    BeginsAPath,
    /// The kernel read the interface of the symbol `name`, whose bound is long, and of each symbol that it entails. The read stands for those reads
    /// (`antt_text::digest::DigestsOf::entailed_hash`). Only a declaration group's record holds such reads; a module's cached file has them one by one. Since format 23.
    Entails,
}

/// The two hash values of the reads that hold a yes or a no, as [`ReadKind::NameTaken`].
pub const NAME_TAKEN: Digest = Digest([1; 32]);

pub const NAME_FREE: Digest = Digest([0; 32]);

/// The hash of a [`ReadKind::Named`] read that found nothing in the table of a part which lacks rows: the module may have the name.
pub const NAME_NOT_CARRIED: Digest = Digest([2; 32]);

impl ReadKind {
    /// The kind's name in text (`antt print` of a pack or an artifact; cache-debug lines).
    pub fn word(self) -> &'static str {
        match self {
            ReadKind::Scope => "scope",
            ReadKind::Iface => "interface",
            ReadKind::Body => "body",
            ReadKind::ConShared => "con-shared",
            ReadKind::NameTaken => "name-taken",
            ReadKind::ModuleNamed => "module-named",
            ReadKind::Standing => "standing",
            ReadKind::Brought => "brought",
            ReadKind::HeaderBrings => "header-brings",
            ReadKind::Named => "named",
            ReadKind::RestsOn => "rests-on",
            ReadKind::Instances => "instances",
            ReadKind::BeginsAPath => "begins-a-path",
            ReadKind::Entails => "entails",
        }
    }

    #[inline]
    pub fn tag(self) -> u8 {
        match self {
            ReadKind::Scope => 0,
            ReadKind::Iface => 1,
            ReadKind::Body => 2,
            ReadKind::ConShared => 5,
            ReadKind::NameTaken => 6,
            ReadKind::ModuleNamed => 7,
            ReadKind::Standing => 8,
            ReadKind::Brought => 9,
            ReadKind::Named => 10,
            ReadKind::HeaderBrings => 11,
            ReadKind::RestsOn => 12,
            ReadKind::Instances => 13,
            ReadKind::BeginsAPath => 14,
            ReadKind::Entails => 15,
        }
    }
    /// (tags 3 and 4 are reserved and never written; there is no read per
    /// constructor CANDIDATE, since candidate sets are folded into the group's key)
    #[inline]
    pub fn of_tag(t: u8) -> Option<ReadKind> {
        match t {
            0 => Some(ReadKind::Scope),
            1 => Some(ReadKind::Iface),
            2 => Some(ReadKind::Body),
            5 => Some(ReadKind::ConShared),
            6 => Some(ReadKind::NameTaken),
            7 => Some(ReadKind::ModuleNamed),
            8 => Some(ReadKind::Standing),
            9 => Some(ReadKind::Brought),
            10 => Some(ReadKind::Named),
            11 => Some(ReadKind::HeaderBrings),
            12 => Some(ReadKind::RestsOn),
            13 => Some(ReadKind::Instances),
            14 => Some(ReadKind::BeginsAPath),
            15 => Some(ReadKind::Entails),
            _ => None,
        }
    }
}

/// One read: what was read (a stable name), how, and the hash of what was seen.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Read {
    pub kind: ReadKind,
    pub name: Arc<str>,
    pub hash: Digest,
}

/// A read that a cached file lists, with the module that owns what it names (format 26): `None` for a read that
/// needs no owner, since no edit of another module can move it (the build's own items; a bare name found free; what
/// counts as a module's name); or, in a file marked `--@ unowned`, for one that was found to be nobody's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedRead {
    pub read: Read,
    pub owner: Option<Arc<str>>,
}

/// The reads blob: `ARD2`, the distinct names (a count, each a length and its
/// UTF-8), among them the owners', then the reads (a count; each a kind
/// tag byte as in the record packs, an index into the names, the 32-byte hash, and its owner: 0 for none, else
/// one more than an index into the names) — integers in the
/// packs' varint form ([`crate::bytes`]). The reads are written sorted by
/// (name, kind, hash, owner), whatever order they come in, so the bytes are a function of the set:
/// two reads of one name and kind, with hashes or owners apart, must not keep their coming order.
pub fn encode_reads(reads: &[OwnedRead]) -> Vec<u8> {
    use crate::bytes::{put_str, put_uint};
    let mut reads: Vec<&OwnedRead> = reads.iter().collect();
    fn key(r: &OwnedRead) -> (&str, u8, &[u8; 32], Option<&str>) {
        let read = &r.read;
        (
            &read.name,
            read.kind.tag(),
            &read.hash.0,
            r.owner.as_deref(),
        )
    }
    reads.sort_by(|a, b| key(a).cmp(&key(b)));
    // (the reads' names are in order by now, and the owners are few)
    let owners: BTreeSet<&str> = reads.iter().filter_map(|r| r.owner.as_deref()).collect();
    let mut table: Vec<&str> = reads.iter().map(|r| &*r.read.name).collect();
    table.dedup();
    table.extend(&owners);
    table.sort();
    table.dedup();
    let place = |name: &str| table.binary_search(&name).expect("it is in the table") as u64;
    let index: BTreeMap<&str, u64> = owners.iter().map(|it| (*it, place(it))).collect();
    let mut out = Vec::with_capacity(
        16 + table.iter().map(|n| n.len() + 2).sum::<usize>() + reads.len() * 38,
    );
    out.extend_from_slice(b"ARD2");
    put_uint(&mut out, table.len() as u64);
    for name in &table {
        put_str(&mut out, name);
    }
    put_uint(&mut out, reads.len() as u64);
    let mut at = 0;
    for r in &reads {
        at += table[at..]
            .iter()
            .take_while(|it| ***it != *r.read.name)
            .count();
        out.push(r.read.kind.tag());
        put_uint(&mut out, at as u64);
        out.extend_from_slice(&r.read.hash.0);
        put_uint(&mut out, r.owner.as_deref().map_or(0, |o| index[o] + 1));
    }
    out
}

/// A reads blob ([`encode_reads`]) taken apart where it lies: the names are pieces of the blob, and nothing of it is copied but the hashes. A run judges
/// every kept file by its reads, and then lets go of them.
#[derive(Clone, Debug)]
pub struct ReadsIn<'b> {
    /// the blob's table of names, the owners' among them
    names: Vec<&'b str>,
    reads: Vec<ReadIn>,
}

/// One read of a [`ReadsIn`].
#[derive(Clone, Copy, Debug)]
struct ReadIn {
    kind: ReadKind,
    /// its name's place in the table
    name: usize,
    hash: Digest,
    /// its owner's place in the table
    owner: Option<usize>,
}

/// A read that a cached file lists, as an [`OwnedRead`] has it, with the texts borrowed.
#[derive(Clone, Copy, Debug)]
pub struct ReadRef<'a> {
    pub kind: ReadKind,
    pub name: &'a str,
    pub hash: Digest,
    pub owner: Option<&'a str>,
}

impl OwnedRead {
    pub fn by_ref(&self) -> ReadRef<'_> {
        ReadRef {
            kind: self.read.kind,
            name: &self.read.name,
            hash: self.read.hash,
            owner: self.owner.as_deref(),
        }
    }
}

impl<'b> ReadsIn<'b> {
    /// `Err` names what is malformed.
    pub fn decode(blob: &'b [u8]) -> Result<ReadsIn<'b>, String> {
        let mut c = crate::bytes::Reader {
            bytes: blob,
            pos: 0,
        };
        if c.take(4)? != b"ARD2" {
            return Err("no ARD2 magic".into());
        }
        let n_names = c.uint()? as usize;
        let mut names: Vec<&'b str> = Vec::with_capacity(n_names.min(1 << 16));
        for _ in 0..n_names {
            names.push(c.str()?);
        }
        let named = |ix: usize| match ix < names.len() {
            true => Ok(ix),
            false => Err(format!("read name index {ix} of {}", names.len())),
        };
        let n_reads = c.uint()? as usize;
        let mut reads = Vec::with_capacity(n_reads.min(1 << 16));
        for _ in 0..n_reads {
            let tag = c.take(1)?[0];
            let kind =
                ReadKind::of_tag(tag).ok_or_else(|| format!("unknown read kind tag {tag}"))?;
            let name = named(c.uint()? as usize)?;
            let hash = Digest(c.hash()?);
            let owner = match c.uint()? as usize {
                0 => None,
                ix => Some(named(ix - 1)?),
            };
            reads.push(ReadIn {
                kind,
                name,
                hash,
                owner,
            });
        }
        if c.pos != blob.len() {
            return Err(format!(
                "{} stray byte(s) after the reads",
                blob.len() - c.pos
            ));
        }
        Ok(ReadsIn { names, reads })
    }

    /// How many reads there are.
    pub fn len(&self) -> usize {
        self.reads.len()
    }

    pub fn is_empty(&self) -> bool {
        self.reads.is_empty()
    }

    /// How many names the table has: every place that [`ReadsIn::with_owners_places`] gives is less.
    pub fn names(&self) -> usize {
        self.names.len()
    }

    /// The reads, in the blob's order.
    pub fn iter(&self) -> impl Iterator<Item = ReadRef<'b>> + '_ {
        self.with_owners_places().map(|(r, _)| r)
    }

    /// The reads, in the blob's order, each with its owner's place in the table of names. Reads that have one place have one owner, so what is found out
    /// about an owner can be kept by its place.
    pub fn with_owners_places(&self) -> impl Iterator<Item = (ReadRef<'b>, Option<usize>)> + '_ {
        self.reads.iter().map(|r| {
            let read = ReadRef {
                kind: r.kind,
                name: self.names[r.name],
                hash: r.hash,
                owner: r.owner.map(|at| self.names[at]),
            };
            (read, r.owner)
        })
    }

    /// Drops the reads that have no owner.
    pub fn keep_the_owned(&mut self) {
        self.reads.retain(|r| r.owner.is_some());
    }

    /// The reads with their texts copied: each name of the table that a read has, once.
    pub fn owned(&self) -> Vec<OwnedRead> {
        self.owned_if(|_, _| true)
    }

    /// [`ReadsIn::owned`], of those that are `wanted`, which is handed what [`ReadsIn::with_owners_places`] gives.
    pub fn owned_if(
        &self,
        mut wanted: impl FnMut(ReadRef<'b>, Option<usize>) -> bool,
    ) -> Vec<OwnedRead> {
        let mut copies: Vec<Option<Arc<str>>> = vec![None; self.names.len()];
        let mut copy =
            |at: usize| Arc::clone(copies[at].get_or_insert_with(|| self.names[at].into()));
        (self.reads.iter().zip(self.with_owners_places()))
            .filter(|(_, (read, owner))| wanted(*read, *owner))
            .map(|(r, _)| OwnedRead {
                read: Read {
                    kind: r.kind,
                    name: copy(r.name),
                    hash: r.hash,
                },
                owner: r.owner.map(&mut copy),
            })
            .collect()
    }
}

/// The name of a [`ReadKind::Named`] read: the view (`all` rows, or the `pub` ones) and the spelling. (A spelling holds no blank.)
pub fn named_read(whole: bool, spelling: &str) -> String {
    format!("{} {spelling}", if whole { "all" } else { "pub" })
}

/// A module that the reading of a text's names led to. The text's own module is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walked {
    /// the module's own whole name, whatever the text writes for it
    pub module: Arc<str>,
    /// the first name whose reading led to it, in the order in which antt reads the text; for [`Led::ByName`], the first that led into it
    pub at: Span,
    /// whether a name led into the module, or it only declares an item that was named
    pub by: Led,
}

impl Walked {
    pub fn words(&self) -> String {
        let how = match self.by {
            Led::ByName => "n",
            Led::ByAnItem => "i",
        };
        format!("{} {} {} {how}", self.module, self.at.start, self.at.end)
    }
}

/// How the reading of names led to a module ([`Walked::by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Led {
    /// A name led into the module itself: a `use` line names it, or a path goes through it or ends in it, through any alias or `pub use`. (A
    /// module that a path only passes by its `mod` line, as `lib` and `lib.A` in `lib.A.B.x`, is not listed unless the file holds its table for
    /// another reason: the name `lib.A.B` tells of them.)
    ByName,
    /// No name led into the module, but it declares an item that a `use` leaf brings or that a path ends in: another module passes the item on by
    /// `pub use`.
    ByAnItem,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_reads_is_a_function_of_the_set() {
        let read = |byte: u8, owner: &str| OwnedRead {
            read: Read {
                kind: ReadKind::Scope,
                name: "x".into(),
                hash: Digest([byte; 32]),
            },
            owner: Some(owner.into()),
        };
        let (one, two) = (read(1, "a"), read(2, "b"));
        assert_eq!(
            encode_reads(&[one.clone(), two.clone()]),
            encode_reads(&[two, one])
        );
    }
}
