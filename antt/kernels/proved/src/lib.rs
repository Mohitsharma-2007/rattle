// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! antt-judge's calls (wire.md), over the proved kernel.
//!
//! This file is what a yes takes on trust beside the proof: that `Hand::part` says yes only when `admit::prepare`, `admit::judge`,
//! `admit::names` and (but for a judgment) `admit::commit` have returned on what `wire::part` read; that a hand's table is an earlier state of the
//! session's; and that nothing else changes either. A task reads the table and answers with a number, so none of its trees outlasts it.
//! Also on trust: `books::key_of`, the first byte of `books::answer`, the texts of `books::built_in`,
//! and that every part of a session is read with the same `Names`, each frame to its end unless the door never says yes again.
//! That the theorems' premises hold is the word of census.rs.
//! `admit::packs` and then `admit::shelve` may stand for `admit::commit`, and `admit::unshelve` may run between parts,
//! with what `admit::unpacked` made of a copy from the shelf.
//! No tree of a draft heap gets into the session or to a lasting machine, and a memo that has held one is emptied before it is used again.
//! Every lasting heap lives as long as the session.
#![deny(unsafe_code)]
extern crate antt_proved_kernel as kernel;
extern crate antt_proved_store as store;
extern crate antt_proved_wide as wide;

mod books;
mod census;
mod grammar;
mod share;
mod shelf;

pub use census::Census;
use grammar::Items;
use kernel::admit;
pub use kernel::advice::native::operations;
use kernel::advice::{self, Advice, Stop};
use kernel::globals::{G, key, store_row, stored};
use kernel::machine::M;
use kernel::packed::Packed;
use kernel::tag::*;
use kernel::wire::{self, Body, Part, Told};
use share::Share;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

/// One for a session. If there was no address space for it, every answer is the limit of memory.
#[derive(Clone)]
pub struct Kernel(Option<Arc<Shared>>);

/// It may outlive the borrow of its kernel.
pub struct Door {
    shared: Option<Arc<Shared>>,
    told: Told,
    shut: bool,
}

struct Shared {
    /// those that no exchange is using
    hands: Mutex<Vec<Box<Hand>>>,
    table: Mutex<Table>,
    /// one is held while a body is unpacked, and is taken before `table`
    turns: [Mutex<()>; 32],
    names: advice::door::Names,
    held: shelf::Held,
    pool: store::Pool,
    /// each hand's, kept here since its trees outlast the hand
    loaders: Mutex<Vec<Loader>>,
}

/// A lasting machine, which one hand uses at a time.
type Loader = Arc<Mutex<(M, Share)>>;

struct Table {
    /// a lasting machine
    m: M,
    session: admit::Session,
    /// each row that was written, with its key
    log: Vec<(u64, store::T)>,
    items: Items,
    /// a `commit` did not return (a caller that is already unwinding poisons no lock)
    torn: bool,
    _share: Share,
}

/// What an exchange works with.
struct Hand {
    m: M,
    g: G,
    /// for the texts of a part that are not to stay as trees
    draft: M,
    loader: Loader,
    /// how much of the log `g` has
    known: usize,
    /// steps and bytes
    limits: [u64; 2],
    cost: [u64; 2],
    items: Items,
    /// the stack on which it last ran, whose processor may still hold it
    floor: usize,
    _shares: [Share; 2],
}

enum Said {
    Differ,
    No(u8),
    Limit(u8),
    Broke,
}

impl From<u8> for Said {
    fn from(kind: u8) -> Said {
        Said::No(kind)
    }
}

fn within<X>(work: impl FnOnce() -> X) -> Result<X, Said> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|why| match why.downcast_ref() {
        Some(&Stop::No(kind)) => Said::No(kind),
        Some(&Stop::Limit(kind)) => Said::Limit(kind),
        None if why.is::<store::Full>() => Said::Limit(0),
        None if why.is::<store::NoRoom>() => Said::Limit(7),
        None => Said::Broke,
    })
}

#[allow(unsafe_code)]
fn machine(lasting: bool) -> (M, Share) {
    let share = Share::take();
    // SAFETY: see the head of this file.
    let (h, memo) = unsafe { store::new(lasting, advice::CELLED, share.bytes) };
    (
        M {
            h,
            memo,
            adv: Advice {
                most: u64::MAX,
                until: u64::MAX,
                ..Advice::default()
            },
        },
        share,
    )
}

#[allow(unsafe_code)]
fn loader(pool: &store::Pool, draft: bool) -> (M, Share) {
    let (mut m, share) = machine(true);
    // SAFETY: see the head of this file.
    unsafe { store::join(&mut m.h, pool, draft) };
    m.adv.door.loads = true;
    (m, share)
}

fn untold() -> Told {
    Told {
        names: Vec::new(),
        levels: Vec::new(),
    }
}

#[cfg(not(panic = "unwind"))]
compile_error!("a refusal of this kernel unwinds, so build it with panic = \"unwind\"");

#[inline(never)]
fn successor(n: u8) -> u8 {
    n + 1
}

/// Whether an overflow panics in each of the four crates. Stable Rust tells only by a trial, for which the panic hook is silenced.
static OVERFLOW_PANICS: LazyLock<bool> = LazyLock::new(|| {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| ()));
    let all = [
        successor,
        advice::successor,
        store::successor,
        wide::successor,
    ];
    let panics = all
        .iter()
        .all(|it| catch_unwind(|| it(std::hint::black_box(255))).is_err());
    std::panic::set_hook(hook);
    panics
});

impl Kernel {
    /// # Panics
    /// In a build with no overflow checks.
    pub fn open() -> Kernel {
        assert!(
            *OVERFLOW_PANICS,
            "the antt-proved crates were built without overflow checks, which their proof needs. Set overflow-checks = true in the profile of the root workspace"
        );
        let Ok(pool) = within(store::Pool::open) else {
            return Kernel(None);
        };
        let Ok((mut m, _share)) = within(|| loader(&pool, false)) else {
            return Kernel(None);
        };
        let Ok(session) = within(|| admit::begin(&mut m)) else {
            return Kernel(None);
        };
        let mut table = Table {
            m,
            session,
            log: Vec::new(),
            items: Items::default(),
            torn: false,
            _share,
        };
        table.written(key(COE, 0));
        let (hands, turns, names, held, loaders) = Default::default();
        Kernel(Some(Arc::new(Shared {
            hands,
            table: Mutex::new(table),
            turns,
            names,
            held,
            pool,
            loaders,
        })))
    }

    pub fn connect(&self) -> Door {
        Door {
            shared: self.0.clone(),
            told: untold(),
            shut: false,
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Table> {
        // (it is mostly held for less time than a sleep takes)
        let soon = (0..64).find_map(|_| {
            self.table
                .try_lock()
                .inspect_err(|_| (0..32).for_each(|_| std::hint::spin_loop()))
                .ok()
        });
        let table = soon.unwrap_or_else(|| self.table.lock().unwrap_or_else(|_| store::no_room()));
        // (the door that tore it gave the true reason)
        if table.torn {
            store::no_room()
        }
        table
    }

    fn hand(&self, floor: usize) -> Box<Hand> {
        let idle = {
            let mut all = self.hands.lock().expect("hands");
            all.iter()
                .position(|it| it.floor == floor)
                .map(|k| all.remove(k))
                .or_else(|| all.pop())
        };
        idle.unwrap_or_else(|| {
            let ((mut m, a), (draft, b), g) = (
                machine(false),
                loader(&self.pool, true),
                G {
                    pages: Vec::new(),
                    draft: store::none(),
                    stage: 0,
                },
            );
            let items = books::join(&mut m.adv, &self.lock());
            let unused = self
                .loaders
                .lock()
                .expect("loaders")
                .iter()
                .find(|it| Arc::strong_count(it) == 1)
                .cloned();
            let loader = unused.unwrap_or_else(|| {
                let it = Arc::new(Mutex::new(loader(&self.pool, false)));
                self.loaders.lock().expect("loaders").push(it.clone());
                it
            });
            Box::new(Hand {
                m,
                g,
                draft,
                loader,
                known: 0,
                limits: [0; 2],
                cost: [0; 2],
                items,
                floor,
                _shares: [a, b],
            })
        })
    }
}

impl Door {
    /// Runs on the caller's thread, and does not go below the address `floor` of its stack (0: no limit).
    /// `false`: the bytes are no frame, or the kernel broke; the door is not used again. It never unwinds.
    pub fn exchange(&mut self, frame: &[u8], floor: usize, answer: &mut Vec<u8>) -> bool {
        let Some(shared) = &self.shared else {
            answer.extend([3, 7, 0, 0, 0, 0, 0, 0, 0]);
            return true;
        };
        let whole = || {
            let mut hand = shared.hand(floor);
            (hand.floor, hand.m.adv.floor) = (floor, floor.saturating_add(1 << 17));
            match hand.frame(shared, &mut self.told, frame) {
                Err(why @ (Said::Broke | Said::No(NO_FRAME))) => return Err(why),
                said => books::answer(&mut hand, said, answer),
            }
            shared.hands.lock().expect("hands").push(hand);
            Ok(())
        };
        if let Some(Err(why)) = (!self.shut).then(|| within(whole).flatten()) {
            if let Said::Limit(_) = why {
                // (`told` may lack some of the frame, so from here on every answer of this door is the limit of memory)
                self.shared = None;
                return self.exchange(frame, floor, answer);
            }
            answer.extend(
                if let Said::No(_) = why {
                    ""
                } else {
                    "the kernel broke"
                }
                .bytes(),
            );
            self.shut = true;
        }
        !self.shut
    }
}

impl Hand {
    fn frame(&mut self, shared: &Shared, told: &mut Told, frame: &[u8]) -> Result<(), Said> {
        let (mut at, mut said) = (0, Ok(()));
        (self.limits, self.cost) = (
            [wire::uint(frame, &mut at), wire::uint(frame, &mut at)],
            [0; 2],
        );
        let first = at;
        // (after any answer the door has been told all that the frame tells)
        while at < frame.len() {
            let (from, p) = (
                at,
                within(|| wire::part(&shared.names, frame, &mut at, told)).map_err(|_| NO_FRAME)?,
            );
            grammar::want(
                !matches!(frame[from], 1..=5) || (from, at) == (first, frame.len()),
                NO_FRAME,
            )?;
            said = said.and_then(|()| match &p.body {
                Body::BuiltIn(name) => {
                    let (bytes, told) = (books::built_in(p.id, name)?, &mut untold());
                    let (p, limits) = (
                        wire::part(&shared.names, &bytes, &mut 0, told),
                        std::mem::replace(&mut self.limits, [u64::MAX; 2]),
                    );
                    (self.part(shared, told, &p, &bytes), self.limits = limits).0
                }
                _ => self.part(shared, told, &p, frame),
            });
        }
        said
    }

    fn part(&mut self, shared: &Shared, told: &Told, p: &Part, frame: &[u8]) -> Result<(), Said> {
        books::note_mentions(&mut self.m.adv, p);
        self.items.refresh();
        let reading = books::steps_of_reading(self.limits[0]);
        let (plan, faces) =
            within(|| grammar::walk(&self.items, &told.levels, p, reading, self.limits[1]))??;
        let loader = self.loader.clone();
        let lasting = &mut loader.lock().unwrap_or_else(|it| it.into_inner()).0;
        (lasting.adv.floor, self.draft.adv.floor) = (self.m.adv.floor, self.m.adv.floor);
        self.catch_up(shared.lock());
        let (mut drafted, mut due, mut stops) = (
            shelf::is_drafted(p),
            shelf::due(&shared.held, &self.g, p),
            0,
        );
        let (row, answer) = loop {
            if !due.is_empty() {
                self.unshelve(shared, lasting, |s| shelf::places(s, p, &due, stops))?;
            }
            let prepare = |m: &mut M| {
                books::begin_reading(&mut m.adv, reading);
                let row = within(|| admit::prepare(m, &self.g, &told.levels, p, &plan));
                m.adv.most = u64::MAX;
                row
            };
            let draft = drafted.then(|| {
                (
                    store::reset(&mut self.draft.h, &mut self.draft.memo, usize::MAX),
                    prepare(&mut self.draft),
                )
                    .1
            });
            // (what does not fit in the draft heap goes to the lasting one)
            let draft = draft.filter(|it| !matches!(it, Err(Said::Limit(0))));
            drafted = draft.is_some();
            let row = draft.unwrap_or_else(|| prepare(lasting))?;
            faces?;
            self.items.takes(p)?;
            if !p.trusted {
                store::reset(
                    &mut self.m.h,
                    &mut self.m.memo,
                    self.limits[1].max(1 << 12) as usize,
                );
                books::begin_task(self, p);
            }
            let answer = within(|| admit::judge(&mut self.m, &mut self.g, p, row));
            let Some(id) = self.m.adv.door.wanted.take() else {
                break (row, answer);
            };
            (due, stops) = (vec![id], stops + 1);
        };
        books::end_task(self, p);
        if let Body::Judge(..) = p.body {
            return if answer? == 0 {
                Ok(())
            } else {
                Err(Said::Differ)
            };
        }
        let named = within(|| admit::names(lasting, p))?;
        if answer.is_err() {
            // (these refusals speak first)
            books::heights(&shared.lock(), p, &named)?;
        }
        let answer = answer.map_err(|why| match (why, &p.body) {
            // (bind.rs looks for what a definition of the operation has to hold)
            (Said::Broke, Body::BindSort(_) | Body::BindOp(..)) => Said::No(INVALID_SIGNATURE),
            (why, _) => why,
        })?;
        let packed = drafted.then(|| {
            let [ty, whole] = [store::kid(row, 0), row].map(|t| shelf::pack(&self.draft.h, t));
            assert!(
                !ty.given
                    .iter()
                    .chain(&whole.given)
                    .any(|&t| store::owns(&self.draft.h, t))
            );
            within(|| {
                (
                    admit::packs(&mut self.draft.h, lasting, row, &ty, &whole),
                    whole,
                )
            })
        });
        let packed = packed.transpose()?;
        let notes = books::notes(&mut self.m.adv, &self.items, p, row, frame);
        // (so that a full heap is as a rule a limit of this part, and does not tear the table)
        within(|| store::make_room(&mut lasting.h, (1 << 18) + 8 * named.len()))?;
        let t = &mut *shared.lock();
        let heights = books::heights(t, p, &named)?;
        within(|| books::enter(t, p, notes))??;
        t.torn = true;
        match packed {
            Some((head, whole)) => {
                admit::shelve(lasting, &mut t.session, p, head, whole, named, &heights)
            }
            None => admit::commit(lasting, &mut t.session, p, row, answer, named, &heights),
        }
        t.written(books::key_of(p));
        t.torn = false;
        Ok(())
    }

    /// Unpacks without holding the table's lock. One hand at a time unpacks a body, and one at a time a large one.
    fn unshelve(
        &mut self,
        shared: &Shared,
        lasting: &mut M,
        places: impl FnOnce(&admit::Session) -> Vec<usize>,
    ) -> Result<(), Said> {
        let t = shared.lock();
        let all = Vec::from_iter(places(&t.session).into_iter().map(|place| {
            let large = t.session.shelf[place].row.code.len() > 1 << 16;
            (place, if large { 0 } else { place % shared.turns.len() })
        }));
        drop(t);
        for (place, turn) in all {
            let _turn = shared.turns[turn]
                .lock()
                .unwrap_or_else(|it| it.into_inner());
            let t = shared.lock();
            let admit::Shelved { id, row } = &t.session.shelf[place];
            if row.code.is_empty() {
                continue;
            }
            let (given, code) = (row.given.clone(), row.code.clone());
            let copy = admit::Shelved {
                id: *id,
                row: Packed { given, code },
            };
            drop(t);
            let (key, row) = within(|| admit::unpacked(lasting, &copy))?;
            let mut t = shared.lock();
            admit::unshelve(&mut t.session, place, key, row);
            t.written(key);
        }
        self.catch_up(shared.lock());
        Ok(())
    }

    /// Makes `g` the session's table as it is now. The rows are stored in order once the lock is free; a hand that unwinds here is dropped.
    fn catch_up(&mut self, t: MutexGuard<Table>) {
        let new = t.log[self.known..].to_vec();
        (self.g.draft, self.g.stage) = (t.session.g.draft, t.session.g.stage);
        (self.known, self.m.adv.door.sorts) = (t.log.len(), t.items.sorts);
        drop(t);
        for (key, row) in new {
            store_row(&mut self.g.pages, key, row);
        }
    }
}

impl Table {
    fn written(&mut self, key: u64) {
        self.log.push((key, stored(&self.session.g.pages, key)));
    }
}
