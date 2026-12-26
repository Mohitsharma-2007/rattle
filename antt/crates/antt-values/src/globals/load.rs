// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Modified by RattleX Contributors, 2026.

//! From the bytes of a part to terms, on trust: one pass reads the nodes, and one builds them when what they name is there.

use super::*;
use crate::hash::Set;
use crate::level::MOST_PARAMETERS;
use crate::limit::{Limit, No, Res, limit, narrow, want};
use crate::machine::Machine;
use crate::raw::words_as;
use crate::reads::{ELIMINATED, LITERAL};
use crate::term::tag::*;
use crate::term::*;

pub struct Reader<'a>(pub &'a [u8]);

/// The bytes are no part.
pub const CUT: No = No("");

impl<'a> Reader<'a> {
    #[inline(always)]
    pub fn u8(&mut self) -> Res<u8> {
        let (&it, rest) = self.0.split_first().ok_or(CUT)?;
        self.0 = rest;
        Ok(it)
    }

    #[inline(always)]
    pub fn uint(&mut self) -> Res<u64> {
        match *self.0 {
            // one byte or two, told apart without a branch
            [a, b, ..] if a & b < 128 => {
                let more = a >> 7;
                self.0 = &self.0[1 + usize::from(more)..];
                Ok(u64::from(a & 127) | u64::from(b * more) << 7)
            }
            _ => u64::try_from(self.wide()?).map_err(|_| CUT),
        }
    }

    #[inline(never)]
    pub fn wide(&mut self) -> Res<u128> {
        let mut v = 0;
        for shift in (0..128).step_by(7) {
            let b = self.u8()?;
            if shift == 126 && b > 3 {
                return Err(CUT);
            }
            v |= u128::from(b & 127) << shift;
            if b < 128 {
                return Ok(v);
            }
        }
        Err(CUT)
    }

    #[inline(always)]
    pub fn u32(&mut self) -> Res<u32> {
        u32::try_from(self.uint()?).map_err(|_| CUT)
    }

    /// A child of node `i`.
    #[inline(always)]
    fn back(&mut self, i: u32) -> Res<u32> {
        i.checked_sub(self.u32()?).filter(|&k| k < i).ok_or(CUT)
    }

    pub fn bytes(&mut self) -> Res<&'a [u8]> {
        let n = usize::try_from(self.uint()?).map_err(|_| CUT)?;
        let it;
        (it, self.0) = self.0.split_at_checked(n).ok_or(CUT)?;
        Ok(it)
    }

    /// How many level parameters an item has.
    pub fn parameters(&mut self) -> Res<u32> {
        let all = self.list(|r| r.bytes().map(drop))?.len();
        if all > MOST_PARAMETERS as usize {
            limit(Limit::Ids)
        }
        Ok(all as u32)
    }

    pub fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        (0..self.uint()?).map(|_| one(self)).collect()
    }

    pub fn level(&mut self, b: &mut Builder) -> Res<Level> {
        let (n, pairs) = (self.uint()?, self.list(|r| Ok((r.u32()?, r.uint()?)))?);
        Ok(b.level(n, pairs))
    }
}

/// A node of the part, whose children are `Nodes::kids` from `at` on; those of an application are `at` and `len`.
#[derive(Clone, Copy, Default)]
struct Raw {
    tag: u8,
    /// of a reference the item, on the wire and then here; of an application, how many arguments its node has
    id: u32,
    /// a sort or constructor; of an application, how many arguments a node with its head may have
    k: u32,
    /// a name, labels or levels
    n: u32,
    at: u32,
    len: u32,
    tm: Tm,
}

/// Tag 51 is a blank.
const WRITTEN_BLANK: u8 = NAT;
const LEFT_OUT: u8 = u8::MAX;

#[derive(Default)]
pub struct Nodes {
    all: Vec<Raw>,
    kids: Vec<u32>,
    names: Vec<Name>,
    levels: Vec<Level>,
    /// the nodes that name items, and literals
    named: Vec<u32>,
    ops: Vec<u32>,
    spine: Vec<u32>,
    /// of the literals
    bytes: Vec<u8>,
    /// further terms that a node was found to be
    met: Set<(u32, Tm)>,
}

impl Nodes {
    pub fn holds_much(&self) -> bool {
        self.all.capacity() > 1 << 14 || self.bytes.capacity() > 1 << 16
    }

    pub fn read(&mut self, b: &mut Builder, r: &mut Reader) -> Res {
        let Nodes {
            all,
            kids,
            names,
            levels,
            named,
            ops,
            bytes,
            met,
            ..
        } = self;
        all.clear();
        bytes.clear();
        kids.clear();
        named.clear();
        names.clear();
        levels.clear();
        met.clear();
        let blank = b.name(b"_");
        for i in 0..r.u32()? {
            let mut name = |b: &mut Builder, r: &mut Reader| {
                let at = r.u32()? as usize;
                if at == names.len() {
                    names.push(b.name(r.bytes()?));
                }
                names.get(at).copied().ok_or(CUT)
            };
            let mut level = |b: &mut Builder, r: &mut Reader| {
                let at = r.u32()? as usize;
                if at == levels.len() {
                    levels.push(r.level(b)?);
                }
                levels.get(at).copied().ok_or(CUT)
            };
            let (tag, at) = (r.u8()?, kids.len() as u32);
            let mut it = Raw {
                tag,
                at,
                ..Raw::default()
            };
            let count = match tag {
                APP => {
                    (it.at, it.len) = (r.back(i)?, r.back(i)?);
                    all.push(it);
                    continue;
                }
                VAR => {
                    it.tm = b.var(r.u32()?);
                    0
                }
                TYPE => {
                    let l = level(b, r)?;
                    it.tm = b.mk(Node::Type(l));
                    0
                }
                LIT => {
                    let (of, payload) = (extension(r.bytes()?).ok_or(CUT)?, r.bytes()?);
                    // (refused here: `build` has no way to; the judge refuses it at a root)
                    if of == Extension::Char {
                        one_char(payload).ok_or(CUT)?;
                    }
                    (it.id, it.k, it.n) = (of as u32, narrow(bytes.len()), narrow(payload.len()));
                    bytes.extend(payload);
                    named.push(i);
                    0
                }
                DEF | RECORDTY | DATATY | ELIM | PATHCON | CON | COFSYM => {
                    it.id = r.u32()?;
                    named.push(i);
                    if !matches!(tag, DEF | RECORDTY | COFSYM) {
                        it.k = r.u32()?;
                    }
                    match tag {
                        COFSYM => 0,
                        CON => r.u32()?,
                        _ => {
                            ops.clear();
                            for _ in 0..r.u32()? {
                                ops.push(level(b, r)?.0);
                            }
                            it.n = b.levels(words_as(ops)).0;
                            0
                        }
                    }
                }
                RECTY | REC => {
                    ops.clear();
                    for _ in 0..r.u32()? {
                        ops.push(name(b, r)?.0);
                        kids.push(r.back(i)?);
                    }
                    it.n = b.labels(words_as(ops)).0;
                    0
                }
                PROJ => {
                    kids.push(r.back(i)?);
                    it.n = name(b, r)?.0;
                    0
                }
                LET | PI | LAM | BIND | ILAM | CLAM | EXT | EXTLAM => {
                    it.n = Some(name(b, r)?).filter(|&x| x != blank).map_or(0, |x| x.0);
                    1 + u32::from(tag == PI) + 2 * u32::from(tag == LET)
                }
                WRITTEN_BLANK => {
                    (it.id, it.k, it.n) = (r.u32()?, r.u32()?, r.u32()?);
                    r.u32()?
                }
                ITYPE | I0 | I1 | COFTYPE | COFTOP | COFBOT | PRF => 0,
                PRFTYPE | INS | OUTS => 1,
                THE | COFEQ | COFAND | COFOR | LAMP | EXTBODY => 2,
                SUBTY => 3,
                COE | FCOE | VTY => 4,
                EXTAPP | SYS | TCOE | SPEC | HCOM | VIN | VPROJ | BOX | CAP => r.u32()?,
                _ => return Err(CUT),
            };
            for _ in 0..count {
                kids.push(r.back(i)?);
            }
            it.len = kids.len() as u32 - at;
            all.push(it);
        }
        Ok(())
    }

    /// Each reference gets the item that `item` gives for its tag and its id on the wire.
    pub fn name(&mut self, mut item: impl FnMut(u8, u32) -> u32) {
        for &k in &self.named {
            let it = &mut self.all[k as usize];
            if it.tag != LIT {
                it.id = item(it.tag, it.id);
            }
        }
    }

    pub fn has_literals(&self) -> bool {
        (self.named.iter()).any(|&k| self.all[k as usize].tag == LIT)
    }

    /// The tags and items of the references.
    pub fn references(&self) -> impl Iterator<Item = (u8, u32)> {
        let all = self.named.iter().map(|&k| self.all[k as usize]);
        all.filter(|it| it.tag != LIT).map(|it| (it.tag, it.id))
    }

    /// `own`: the declaration that is being read, with its first constructor.
    pub fn build(&mut self, g: &Globals, b: &mut Builder, own: Option<(u32, ConId)>) {
        for i in 0..self.all.len() {
            let it = self.all[i];
            let (id, ls) = (it.id, Levels(it.n));
            let here = own.filter(|own| own.0 == id);
            let con = || {
                ConId(
                    here.map_or_else(|| g.data(DataId(id)).first_con, |own| own.1)
                        .0
                        + it.k,
                )
            };
            self.all[i].tm = match it.tag {
                _ if it.tm != Tm(0) => continue,
                LEFT_OUT => continue,
                LIT => {
                    let of = [Extension::Nat, Extension::Char, Extension::String][id as usize];
                    literal(b, of, &self.bytes[it.k as usize..][..it.n as usize])
                        .expect("a literal has the bytes of its kind")
                }
                // (an application is made when it is no other's head, and an extension type when it is whole)
                APP => {
                    self.term(b, it.len);
                    let f = self.all[it.at as usize];
                    let (n, room) = match (f.tag, b.terms.node(f.tm)) {
                        (APP, _) if f.id < f.k => (f.id + 1, f.k),
                        (ELIM, Node::Elim(.., shared, _)) => (1, shared),
                        _ => (1, MAX_ARGS as u32),
                    };
                    if n == 1 {
                        self.term(b, it.at);
                    }
                    (self.all[i].id, self.all[i].k) = (n, room);
                    continue;
                }
                EXT => continue,
                EXTBODY => {
                    self.term(b, self.kids[it.at as usize]);
                    continue;
                }
                DEF => g.reference(b, Node::Def(DefId(id), ls)),
                RECORDTY => g.reference(b, Node::Record(RecId(id), ls)),
                DATATY => b.mk(Node::Data(DataId(id), it.k, ls)),
                PATHCON => b.mk(Node::PathCon(con(), ls)),
                ELIM => g.elim_node(b, DataId(id), it.k, ls),
                COFSYM => b.mk(Node::Sym(SymId(id))),
                tag => {
                    let (mut ops, mut names) = (std::mem::take(&mut self.ops), Vec::new());
                    ops.clear();
                    for at in it.at..it.at + it.len {
                        let k = self.kids[at as usize];
                        ops.push(self.term(b, k).0);
                        let kid = self.all[k as usize];
                        names.extend((kid.tag == BIND).then_some(Name(kid.n)));
                    }
                    let (kids, x): (&[Tm], _) = (words_as(&ops), Name(it.n));
                    let t = match tag {
                        BIND => kids[0],
                        SPEC => b.app(kids[0], &kids[1..]),
                        CON => b.mk(Node::Con(con(), kids)),
                        REC => b.mk(Node::Rec(Labels(it.n), kids)),
                        RECTY => b.mk(Node::RecTy(Labels(it.n), kids)),
                        PROJ => b.mk(Node::Proj(kids[0], x)),
                        PI => b.pi(x, kids[0], kids[1]),
                        LET => b.let_in(x, kids[0], kids[1], kids[2]),
                        LAM => b.lam(x, Binder::Term, kids[0]),
                        ILAM => b.lam(x, Binder::Dim, kids[0]),
                        CLAM => b.lam(x, Binder::Cof, kids[0]),
                        LAMP => b.lam(x, Binder::Proof(kids[0]), kids[1]),
                        EXTLAM => b.former(tag, &[x], kids),
                        WRITTEN_BLANK => b.blank(BlankId(id), it.k, it.n, kids),
                        _ => b.former(tag, &names, kids),
                    };
                    self.ops = ops;
                    t
                }
            };
        }
    }

    /// Node `k`, whose parts have been built.
    #[inline]
    pub fn term(&mut self, b: &mut Builder, k: u32) -> Tm {
        match self.all[k as usize].tm {
            Tm(0) => self.finish(b, k),
            t => t,
        }
    }

    fn finish(&mut self, b: &mut Builder, k: u32) -> Tm {
        let (mut it, mut all) = (self.all[k as usize], std::mem::take(&mut self.spine));
        all.clear();
        let kid = |it: Raw, j: u32| self.all[self.kids[(it.at + j) as usize] as usize];
        let t = match it.tag {
            APP => {
                all.resize(it.id as usize, 0);
                for arg in all.iter_mut().rev() {
                    (*arg, it) = (self.all[it.len as usize].tm.0, self.all[it.at as usize]);
                }
                b.app(it.tm, words_as(&all))
            }
            EXT => {
                while it.tag == EXT {
                    all.push(it.n);
                    it = kid(it, 0);
                }
                let faces = b.terms.children(kid(it, 1).tm).as_chunks().0;
                let node = Node::Ext(all.len() as u32, kid(it, 0).tm, faces);
                b.named(node, words_as(&all))
            }
            _ => Tm(0),
        };
        (self.all[k as usize].tm, self.spine) = (t, all);
        t
    }

    /// Whether node `k`, which has only been read, is how the wire has the term. `plain`: no introduction is at its root.
    pub(super) fn is(&mut self, m: &mut Machine, k: u32, put: Tm, plain: bool) -> bool {
        let it = self.all[k as usize];
        if it.tm == put || it.tm != Tm(0) && self.met.contains(&(k, put)) {
            return true;
        }
        m.meter.probe();
        let t = m.as_on_the_wire(put, plain);
        let same = self.is_anew(m, it, t);
        if same && it.tm == Tm(0) {
            self.all[k as usize].tm = put;
        } else if same {
            self.met.insert((k, put));
        }
        same
    }

    fn are(&mut self, m: &mut Machine, (at, len): (u32, u32), put: &[Tm], plain: bool) -> bool {
        let each = |(j, &t)| self.is(m, self.kids[(at + j) as usize], t, plain && j == 0);
        len as usize == put.len() && (0..).zip(put).all(each)
    }

    fn is_anew(&mut self, m: &mut Machine, mut it: Raw, mut t: Tm) -> bool {
        let terms = m.terms;
        let named = |x: Name, n: u32| x.0 == n || n == 0 && terms.spelling(x).eq(*b"_");
        let dimension = |k: usize| terms.dimensions(t).get(k).copied().unwrap_or(Name(0));
        let refers = |id: u32, k: u32, ls| {
            (m.outer_id(id).1, k) == (it.id, it.k) && terms.levels(ls) == terms.levels(Levels(it.n))
        };
        let bytes = |of| (it.tag, it.id) == (LIT, of as u32);
        let payload = self.bytes.get(it.k as usize..(it.k + it.n) as usize);
        let digits = |mut all: &mut dyn Iterator<Item = u8>| {
            let mut rest = payload.into_iter().flatten().copied();
            bytes(Extension::Nat)
                && Iterator::all(&mut all, |b| rest.next().unwrap_or(0) == b)
                && rest.all(|b| b == 0)
        };
        let alike = match terms.node(t) {
            Node::Nat(n) => return digits(&mut n.to_le_bytes().into_iter()),
            Node::Big(n) => return digits(&mut n.iter().flat_map(|d| d.to_le_bytes())),
            Node::Char(c) => {
                return bytes(Extension::Char)
                    && payload == Some(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
            Node::Str(s) => {
                return bytes(Extension::String) && payload == Some(&terms.bytes(s)[..]);
            }
            _ if terms.tag(t) != it.tag => return false,
            Node::Var(x) => return terms.var(it.tm) == Some(x),
            Node::Type(l) => return matches!(terms.node(it.tm), Node::Type(its) if its == l),
            Node::App(..) => {
                let mut head = 0;
                while let Node::App(f, args) = terms.node(t) {
                    for &x in args.iter().rev() {
                        if it.tag != APP || !self.is(m, it.len, x, false) {
                            return false;
                        }
                        (head, it) = (it.at, self.all[it.at as usize]);
                    }
                    t = f;
                }
                return self.is(m, head, t, true);
            }
            Node::Def(d, ls) => refers(d.0, 0, ls),
            Node::Record(r, ls) => refers(r.0, 0, ls),
            Node::Data(d, s, ls) | Node::Elim(d, s, ls, ..) => refers(d.0, s, ls),
            Node::PathCon(c, ls) => refers(m.con_place(c).0.0, m.con_place(c).1, ls),
            Node::Con(c, _) => refers(m.con_place(c).0.0, m.con_place(c).1, Levels::NONE),
            Node::Sym(p) => refers(p.0, 0, Levels::NONE),
            Node::Proj(_, f) => f.0 == it.n,
            Node::RecTy(l, _) | Node::Rec(l, _) => terms.labels(l) == terms.labels(Labels(it.n)),
            Node::Ext(n, family, faces) => {
                for k in 0..n as usize {
                    if it.tag != EXT || !named(dimension(k), it.n) {
                        return false;
                    }
                    it = self.all[self.kids[it.at as usize] as usize];
                }
                let system = self.all[self.kids[(it.at + it.len - 1) as usize] as usize];
                return (it.tag, system.tag) == (EXTBODY, SYS)
                    && self.are(m, (it.at, 1), &[family], false)
                    && self.are(m, (system.at, system.len), faces.as_flattened(), false);
            }
            Node::ExtLam(_) => named(dimension(0), it.n),
            Node::Lam(Binder::Proof(_), _) => true,
            Node::Lam(..) | Node::Pi(..) | Node::Let(..) => named(terms.binder(t), it.n),
            _ => {
                let (kids, mut bound) = (Vec::from_iter(terms.kids(t)), 0..);
                let principal = terms.eliminated(t).is_some();
                let each = |(j, &(c, more)): (u32, &(Tm, u32))| {
                    let k = self.kids[(it.at + j) as usize];
                    if more == 0 {
                        return self.is(m, k, c, principal && j == 0);
                    }
                    let line = self.all[k as usize];
                    let body = self.all[self.kids[line.at as usize] as usize];
                    line.tag == BIND
                        && named(dimension(bound.next().expect("no end")), line.n)
                        && match it.tag {
                            TCOE => {
                                let (head, args) = crate::data::spine(terms, c);
                                let all = [&[head], &args[..]].concat();
                                body.tag == SPEC && self.are(m, (body.at, body.len), &all, false)
                            }
                            _ => self.are(m, (line.at, 1), &[c], false),
                        }
                };
                return kids.len() == it.len as usize && (0..).zip(&kids).all(each);
            }
        };
        let principal = it.tag == PROJ;
        alike && self.are(m, (it.at, it.len), terms.children(t), principal)
    }

    /// A bit for each node under these; with none given, for all nodes.
    fn reached(&self, under: &[u32]) -> Vec<u64> {
        let mut reached = vec![if under.is_empty() { !0 } else { 0 }; self.all.len() / 64 + 1];
        let bit = |k: u32| (k as usize / 64, 1u64 << (k % 64));
        under.iter().for_each(|&k| reached[bit(k).0] |= bit(k).1);
        for i in (0..under.iter().max().map_or(0, |root| root + 1)).rev() {
            let it = self.all[i as usize];
            let below = match it.tag {
                _ if reached[bit(i).0] & bit(i).1 == 0 => &[],
                APP => &[it.at, it.len][..],
                _ => &self.kids[it.at as usize..][..it.len as usize],
            };
            below.iter().for_each(|&k| reached[bit(k).0] |= bit(k).1);
        }
        reached
    }

    /// How many nodes are not under this one.
    pub fn beside(&self, root: u32) -> usize {
        let under = self
            .reached(&[root])
            .iter()
            .map(|it| it.count_ones())
            .sum::<u32>();
        self.all.len() - under as usize
    }

    /// From now on there are only the nodes under this one.
    pub fn only(&mut self, root: u32) {
        let reached = self.reached(&[root]);
        let is = |k: usize| reached[k / 64] >> (k % 64) & 1 == 1;
        self.named.retain(|&k| is(k as usize));
        let out = self.all.iter_mut().enumerate().filter(|it| !is(it.0));
        out.for_each(|it| it.1.tag = LEFT_OUT);
    }

    /// The declarations and symbols that the nodes under these name; with none given, all nodes.
    pub fn mentions(&self, g: &Globals, b: &mut Builder, under: &[u32]) -> List {
        let (reached, bit) = (self.reached(under), |k: u32| {
            (k as usize / 64, 1u64 << (k % 64))
        });
        let named = self
            .named
            .iter()
            .filter(|&&k| reached[bit(k).0] & bit(k).1 != 0);
        let mut all = Vec::from_iter(named.filter_map(|&k| match self.all[k as usize] {
            Raw { tag: DEF, .. } => None,
            Raw { tag: LIT, id, .. } => Some(g.bound[id as usize].get()?.0 | LITERAL),
            Raw { tag: CON, id, .. } => Some(id | LITERAL),
            Raw { tag: ELIM, id, .. } => Some(id | ELIMINATED),
            it => Some(it.id),
        }));
        all.sort_unstable();
        all.dedup();
        b.list(&all)
    }

    /// What a definition's type shows: of a seal, the type and the face.
    pub fn shown(&self, ty: u32, sealed: bool) -> [u32; 2] {
        let at = self.all[ty as usize].at as usize;
        if sealed {
            [self.kids[at], self.kids[at + 1]]
        } else {
            [ty; 2]
        }
    }

    pub fn root(&self, r: &mut Reader) -> Res<u32> {
        let k = r.u32()?;
        want((k as usize) < self.all.len(), CUT.0).map(|()| k)
    }
}

pub fn extension(name: &[u8]) -> Option<Extension> {
    match name {
        b"nat" => Some(Extension::Nat),
        b"char" => Some(Extension::Char),
        b"string" => Some(Extension::String),
        _ => None,
    }
}

fn literal(b: &mut Builder, x: Extension, payload: &[u8]) -> Option<Tm> {
    Some(match x {
        Extension::Nat => {
            let digit = |c: &[u8]| c.iter().rev().fold(0, |w, &b| w << 8 | u64::from(b));
            if payload.len() <= 8 && digit(payload) < SMALL {
                return Some(b.mk(Node::Nat(digit(payload))));
            }
            let digits = Vec::from_iter(payload.chunks(4).map(|c| digit(c) as u32));
            b.mk(Node::Big(&digits))
        }
        Extension::Char => b.mk(Node::Char(one_char(payload)?)),
        Extension::String => {
            let s = b.name(payload);
            b.mk(Node::Str(s))
        }
    })
}

/// The char that a char literal's payload is: one char, and no more.
fn one_char(payload: &[u8]) -> Option<char> {
    let mut chars = str::from_utf8(payload).ok()?.chars();
    chars.next().filter(|_| chars.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leb128_wide_rejects_overflow_past_128_bits() {
        let mut two_pow_128 = [0x80u8; 19];
        two_pow_128[18] = 0x04;
        assert!(Reader(&two_pow_128).wide().is_err());
        assert!(Reader(&two_pow_128).uint().is_err());

        let mut u128_max = [0xffu8; 19];
        u128_max[18] = 0x03;
        assert_eq!(Reader(&u128_max).wide().unwrap(), u128::MAX);
    }

    /// A char literal is written as its one char (write.rs). Other bytes are no part: they are refused where they are
    /// read, and neither taken for their first char nor left for `build` to panic at. Other literals read as before.
    #[test]
    fn a_char_literal_that_is_not_one_char_is_refused() {
        let (g, mut pen, mut nodes) = (Globals::new(1 << 22), Pen::default(), Nodes::default());
        let b = &mut g.terms.build(&mut pen);
        // (a part's nodes that are one literal, read and built)
        let mut literal = |of: &[u8], bytes: &[u8]| {
            let head = [1, LIT, of.len() as u8];
            let part = [&head[..], of, &[bytes.len() as u8], bytes].concat();
            nodes.read(b, &mut Reader(&part))?;
            nodes.build(&g, b, None);
            Ok(nodes.term(b, 0))
        };
        // (the first and the last char of each length in bytes, and four between)
        for c in "\0\x7f\u{80}\u{7ff}\u{800}\u{ffff}\u{10000}\u{10ffff}aé€𝔸".chars() {
            let read = literal(b"char", c.to_string().as_bytes()).map(|t| g.terms.node(t));
            let same = matches!(read, Ok(Node::Char(it)) if it == c);
            assert!(same, "{c:?}: {read:?}");
        }
        for not_one in [&b""[..], b"ab", "éa".as_bytes(), "a𝔸".as_bytes(), b"a\0"] {
            assert_eq!(literal(b"char", not_one), Err(CUT), "{not_one:?}");
        }
        // (no UTF-8: a byte that no char has, a char that is cut short, a surrogate, and a char before such a byte)
        for no_text in [&[0xff][..], &[0xc3], &[0xed, 0xa0, 0x80], &[b'a', 0xff]] {
            assert_eq!(literal(b"char", no_text), Err(CUT), "{no_text:?}");
        }
        // (a text of two chars and a number of one byte that is no text are no char, and are read)
        let text = literal(b"string", b"ab").map(|t| g.terms.node(t));
        assert!(matches!(text, Ok(Node::Str(_))), "{text:?}");
        let number = literal(b"nat", &[0x80]).map(|t| g.terms.node(t));
        assert!(matches!(number, Ok(Node::Nat(128))), "{number:?}");
    }
}
