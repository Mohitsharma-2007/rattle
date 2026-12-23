// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The machine as the core meets it: items as bytes of the wire (docs/kernel/wire.md), values, blanks, limits.

use antt_judge::Kernel;
use antt_values::{
    At, Binder, Cx, Late, Lenv, Levels, Limit, Limits, Machine, Name, Node, Session, Source,
    Stopped, Tm, Val, Worker, Writer,
};
use std::cell::RefCell;

const NAT: u8 = 7;
const DOUBLE: u8 = 9;
const OWED: u8 = 11;
const EMPTY: Cx = Cx::empty(Lenv::NONE);
const NO_LIMIT: Limits = Limits {
    steps: u64::MAX,
    bytes: 1 << 30,
    floor: 0,
};

/// data ℕ where zero : ℕ; suc : ℕ → ℕ
fn naturals() -> Vec<u8> {
    let one_sort = [2, NAT, 0, 0, 0, 0, 0, 1, 0];
    let zero = [0, 0, 0, 0, 0];
    let suc = [1, 1, 1, b'n', 0, 0, 0, 0, 0, 0, 0];
    [&one_sort[..], &[2], &zero, &suc].concat()
}

/// double : ℕ → ℕ = λ n. elim ℕ (λ _. ℕ) zero (λ _ h. suc (suc h)) n
fn double() -> Vec<u8> {
    let nodes: [&[u8]; 15] = [
        &[11, NAT, 0, 0],
        &[5, 0, 1, b'x', 1, 1],
        &[13, NAT, 0, 1, 0, 0, 0],
        &[6, 0, 3],
        &[7, 2, 1],
        &[12, NAT, 0, 0],
        &[7, 2, 1],
        &[0, 0],
        &[12, NAT, 1, 1, 1],
        &[12, NAT, 1, 1, 1],
        &[6, 0, 1],
        &[6, 0, 1],
        &[7, 6, 1],
        &[7, 1, 6],
        &[6, 0, 1],
    ];
    [
        &[1, DOUBLE, 15],
        &nodes.concat()[..],
        &[0, DOUBLE, 0, 1, 14],
    ]
    .concat()
}

/// owed : ℕ, with no body yet
fn owed() -> Vec<u8> {
    vec![1, OWED, 1, 11, NAT, 0, 0, 0, OWED, 4, 0]
}

/// The three items, and which of them were asked for.
struct Items {
    all: [(u8, Vec<u8>); 3],
    gift: Option<Vec<u8>>,
    bound: Vec<Vec<u8>>,
    asked: RefCell<Vec<u8>>,
}

impl Items {
    fn new() -> Items {
        Items {
            all: [(NAT, naturals()), (DOUBLE, double()), (OWED, owed())],
            gift: None,
            bound: Vec::new(),
            asked: RefCell::default(),
        }
    }
}

impl Source for Items {
    fn has_holes(&self, _: u32) -> bool {
        false
    }

    fn item(&self, _: u8, id: u32) -> &[u8] {
        let it = self.all.iter().find(|it| u32::from(it.0) == id);
        self.asked.borrow_mut().push(id as u8);
        &it.expect("an item").1
    }

    fn late(&self, _: u32) -> Late<'_> {
        self.gift.as_deref().map_or(Late::NotYet, Late::Given)
    }

    fn bindings(&self, from: usize) -> Vec<Vec<u8>> {
        self.bound[from..].to_vec()
    }
}

fn task<T>(limits: Limits, work: impl for<'h> FnOnce(&mut Machine<'h>) -> T) -> T {
    Worker::new(&Session::new()).task(&Items::new(), limits, work)
}

fn nat_type(m: &mut Machine) -> Tm {
    let d = m.data_id(NAT.into());
    m.reference(Node::Data(d, 0, Levels::NONE))
}

fn def(m: &mut Machine, id: u8) -> Tm {
    let d = m.def_id(id.into());
    m.reference(Node::Def(d, Levels::NONE))
}

fn suc(m: &mut Machine, t: Tm) -> Tm {
    let c = m.con_id(NAT.into(), 1);
    m.out().mk(Node::Con(c, &[t]))
}

fn nat(m: &mut Machine, n: usize) -> Tm {
    let c = m.con_id(NAT.into(), 0);
    let zero = m.out().mk(Node::Con(c, &[]));
    (0..n).fold(zero, |t, _| suc(m, t))
}

/// double (… (double t))
fn doubled(m: &mut Machine, times: usize, t: Tm) -> Tm {
    let f = def(m, DOUBLE);
    (0..times).fold(t, |t, _| m.out().app(f, &[t]))
}

fn lam(m: &mut Machine, body: Tm) -> Tm {
    m.out().lam(Name(0), Binder::Term, body)
}

fn function_type(m: &mut Machine) -> Tm {
    let n = nat_type(m);
    m.out().pi(Name(0), n, n)
}

fn equal(m: &mut Machine, cx: Cx, ty: Tm, a: Tm, b: Tm) -> bool {
    let [ty, a, b] = [ty, a, b].map(|t| m.eval_in(cx.env, t));
    let there = m.conv(cx.depth as usize, ty, a, b);
    assert_eq!(there, m.conv(cx.depth as usize, ty, b, a));
    there
}

/// The class of the kernel's answer: 0 yes, 1 they differ, 2 no.
fn judged(kernel: &Kernel, part: &[u8]) -> u8 {
    let (limits, mut answer) = ([0x80, 0x80, 0x40, 0x80, 0x80, 0x40], Vec::new());
    let frame = [&limits, part].concat();
    assert!(kernel.connect().exchange(&frame, 0, &mut answer));
    answer[0]
}

#[test]
fn no_width_is_seen_in_dimensions_or_arguments() {
    task(NO_LIMIT, |m| {
        let all = Vec::from_iter((0..5000).map(|_| m.fresh_variable(3, Val::INTERVAL).1));
        let atoms = std::collections::BTreeSet::from_iter(all.iter().filter_map(|it| it.atom()));
        assert!(atoms.len() == all.len() && atoms.iter().all(|&x| m.level_of_atom(x) == 3));
        let [f, x] = [0, 1].map(|k| m.out().var(k));
        let long = (0..200).fold(f, |f, _| m.out().app(f, &[x]));
        assert!(matches!(m.terms.applied(long), (head, args) if head == f && args.len() == 200));
    });
}

#[test]
fn an_item_is_loaded_when_it_is_needed_and_once_a_session() {
    let (session, items) = (Session::new(), Items::new());
    let named = |m: &mut Machine| _ = def(m, DOUBLE);
    Worker::new(&session).task(&items, NO_LIMIT, named);
    assert_eq!(items.asked.take(), []);
    for asked in [&[DOUBLE, NAT][..], &[]] {
        let mut reads = Vec::new();
        Worker::new(&session).task(&items, NO_LIMIT, |m| {
            let (ty, two, four) = (nat_type(m), nat(m, 2), nat(m, 4));
            let call = doubled(m, 1, two);
            assert!(equal(m, EMPTY, ty, call, four));
            m.reads_so_far(|what, id| reads.push((what, id as u8)));
        });
        let mut loaded = items.asked.take();
        loaded.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(loaded, asked);
        // the body of the definition, and the interface of the data type
        assert!(reads.contains(&(1, DOUBLE)) && reads.contains(&(4, NAT)));
    }
}

#[test]
fn conversion_computes_and_tells_apart() {
    task(NO_LIMIT, |m| {
        let (ty, function) = (nat_type(m), function_type(m));
        let (three, twelve, thirteen) = (nat(m, 3), nat(m, 12), nat(m, 13));
        let call = doubled(m, 2, three);
        assert!(equal(m, EMPTY, ty, call, twelve));
        assert!(!equal(m, EMPTY, ty, call, thirteen));

        let of_f = m.eval_in(EMPTY.env, function);
        let (cx, _) = m.assume(EMPTY, of_f);
        let [inner, outer] = [0, 1].map(|x| m.out().var(x));
        let applied = m.out().app(outer, &[inner]);
        let expanded = lam(m, applied);
        assert!(equal(m, cx, function, expanded, inner));
        let [a, b, c] = [call, twelve, thirteen].map(|t| m.out().app(inner, &[t]));
        assert!(equal(m, cx, ty, a, b));
        assert!(!equal(m, cx, ty, a, c));
    });
}

#[test]
fn a_long_numeral_or_text_is_kept_whole() {
    task(NO_LIMIT, |m| {
        let digits = vec![7; (1 << 22) + 5];
        let [long, again, short] =
            [&digits[..], &digits, &digits[..5]].map(|it| m.out().mk(Node::Big(it)));
        assert!(long == again && long != short);
        assert!(matches!(m.node(long), Node::Big(it) if it == digits));
        let v = m.eval_in(EMPTY.env, long);
        let v = m.force(v);
        assert_eq!(m.quote(EMPTY, v), long);

        let text = vec![b'a'; 30_000_000];
        let name = m.out().name(&text);
        assert!(m.terms.bytes(name) == text && m.out().name(&text) == name);

        let more = vec![7; 1 << 23];
        let said = m.catch(|m| _ = m.out().mk(Node::Big(&more)));
        assert_eq!(said, Err(Stopped::Limit(Limit::Rows)));
        let many = vec![long; 1 << 22];
        let said = m.catch(|m| _ = m.out().mk(Node::Rec(antt_values::Labels(0), &many)));
        assert_eq!(said, Err(Stopped::Limit(Limit::Rows)));
    });
}

#[test]
fn an_open_call_is_read_back_folded() {
    task(NO_LIMIT, |m| {
        let ty = nat_type(m);
        let ty = m.eval_in(EMPTY.env, ty);
        let (cx, _) = m.assume(EMPTY, ty);
        let x = m.out().var(0);
        let call = doubled(m, 2, x);
        let v = m.eval_in(cx.env, call);
        let read = m.quote(cx, v);
        assert_eq!(m.show(read, 99), "(@ d9 (@ d9 #0))");
    });
}

#[test]
#[cfg(any(debug_assertions, antt_audit_read_back))]
fn a_misplaced_variable_is_not_held() {
    use antt_values::hold::Held::{Finished, Read};
    task(NO_LIMIT, |m| {
        let ty = nat_type(m);
        let ty = m.eval_in(EMPTY.env, ty);
        let (cx, _) = m.assume(EMPTY, ty);
        let (cx, _) = m.assume(cx, ty);
        let [right, wrong] = [0, 1].map(|x| m.out().var(x)).map(|x| doubled(m, 1, x));
        let v = m.eval_in(cx.env, right);
        for (t, held) in [(right, Some(0)), (wrong, None)] {
            assert_eq!(m.are_held(vec![Read(cx, t, [v, ty])]), held);
            let [new, old] = [t, right].map(|t| lam(m, t));
            let (outer, function) = (m.outer(cx, 1), function_type(m));
            let function = m.eval_in(EMPTY.env, function);
            m.is_of_type(new, outer, Ok(function));
            assert_eq!(m.are_held(vec![Finished(outer, new, old)]), held);
        }
    });
}

#[test]
fn a_long_record_type_is_held_in_one_pass() {
    use antt_values::hold::Held::Finished;
    let steps = 100_000;
    task(Limits { steps, ..NO_LIMIT }, |m| {
        let names = Vec::from_iter((0..2000).map(|k| m.name(&k.to_string())));
        let labels = m.out().labels(&names);
        let (nat, lowest) = (nat_type(m), m.level_nat(0));
        let universe = m.out().mk(Node::Type(lowest));
        let stated = m.out().mk(Node::The(universe, nat));
        let [new, old] = [nat, stated].map(|it| m.out().mk(Node::RecTy(labels, &[it; 2000])));
        assert_eq!(m.are_held(vec![Finished(EMPTY, new, old)]), Some(0));
    });
}

#[test]
#[cfg(antt_audit_read_back)]
#[should_panic(expected = "audit: a reading is not what it was read from")]
fn the_audit_tells_a_wrong_reading() {
    task(NO_LIMIT, |m| {
        let ty = nat_type(m);
        let ty = m.eval_in(EMPTY.env, ty);
        let (cx, x) = m.assume(EMPTY, ty);
        let (cx, y) = m.assume(cx, ty);
        m.audit("a reading", cx.depth, ty, |_| [x, y], &[]);
    });
}

#[test]
fn a_term_is_checked_against_its_type() {
    task(NO_LIMIT, |m| {
        let (ty, function, f) = (nat_type(m), function_type(m), def(m, DOUBLE));
        let [ty, function] = [ty, function].map(|t| m.eval_in(EMPTY.env, t));
        assert!(m.check_in(EMPTY, f, function).is_ok());
        assert!(m.check_in(EMPTY, f, ty).is_err());
    });
}

#[test]
fn conversion_solves_no_blank() {
    task(NO_LIMIT, |m| {
        let (ty, two) = (nat_type(m), nat(m, 2));
        let [ty, two] = [ty, two].map(|t| m.eval_in(EMPTY.env, t));
        let (id, blank) = m.new_blank(EMPTY, ty, 0);
        assert!(m.conv(0, ty, blank, blank));
        assert!(!m.conv(0, ty, blank, two));
        assert!(m.is_wanted(id));
        assert_eq!(m.first_open(blank), Some(Ok(id)));
    });
}

#[test]
fn a_solution_holds_at_every_place_of_its_blank() {
    task(NO_LIMIT, |m| {
        let ty = nat_type(m);
        let of_x = m.eval_in(EMPTY.env, ty);
        let (cx, _) = m.assume(EMPTY, of_x);
        let (id, _) = m.new_blank(cx, of_x, 0);
        let node = m.blank_node(id, cx);
        let (function, two, six) = (lam(m, node), nat(m, 2), nat(m, 6));
        let of = function_type(m);
        let typed = m.out().mk(Node::The(of, function));
        let at_two = m.out().app(typed, &[two]);
        let call = doubled(m, 1, at_two);
        let stuck = m.eval_in(EMPTY.env, call);
        let stuck = m.force(stuck);
        assert_eq!(m.blocker(stuck), Some(id));

        let x = m.out().var(0);
        let tm = suc(m, x);
        m.solve_by(id, At { tm, cx });
        assert_eq!(m.open_blanks(), [0, 0]);
        let six_value = m.eval_in(EMPTY.env, six);
        assert!(m.conv(0, of_x, stuck, six_value));
        assert!(equal(m, EMPTY, ty, call, six));
        let finished = m.zonk(EMPTY, function);
        assert_eq!(m.show(finished, 99), "(λ_ (c7.1 #0))");
    });
}

#[test]
fn a_solution_given_as_a_value_is_read_back() {
    task(NO_LIMIT, |m| {
        let ty = nat_type(m);
        let ty = m.eval_in(EMPTY.env, ty);
        let (cx, x) = m.assume(EMPTY, ty);
        let (first, inner) = m.new_blank(cx, ty, 0);
        let (second, _) = m.new_blank(cx, ty, 0);
        let c = m.con_id(NAT.into(), 1);
        let v = m.con_value(c, &[inner]);
        m.solve(second, v, None);
        assert_eq!(m.first_open(v), Some(Ok(first)));
        m.solve(first, x, None);
        let t = m.finished_term(second).tm;
        assert_eq!(m.show(t, 99), "(c7.1 #0)");
    });
}

#[test]
fn a_blank_that_was_given_up_has_lost_what_was_pruned() {
    task(NO_LIMIT, |m| {
        let (ty, two) = (nat_type(m), nat(m, 2));
        let [ty, two] = [ty, two].map(|t| m.eval_in(EMPTY.env, t));
        let (outer, _) = m.assume(EMPTY, ty);
        let (inner, _) = m.assume(outer, ty);
        let (id, wide) = m.new_blank(inner, ty, 0);
        m.prune_from(id, 1);
        m.give_up_blank(id);
        let t = m.quote(outer, wide);
        assert_eq!(t, m.blank_node(id, outer));
        let c = m.con_id(NAT.into(), 1);
        let [above, three] = [wide, two].map(|it| m.con_value(c, &[it]));
        assert!(!m.conv(1, ty, above, three));
        m.take_up_blank(id, two);
        assert_eq!(m.peek(wide), two);
        assert!(m.conv(1, ty, above, three));
        let function = function_type(m);
        let function = m.eval_in(EMPTY.env, function);
        let (id, wide) = m.new_blank(inner, function, 0);
        let applied = m.app(wide, two);
        m.prune_from(id, 1);
        m.give_up_blank(id);
        let (t, head, at) = (m.quote(outer, applied), m.blank_node(id, outer), nat(m, 2));
        let wanted = m.out().app(head, &[at]);
        assert_eq!(m.show(t, 99), m.show(wanted, 99));
    });
}

#[test]
fn what_the_writer_writes_the_kernel_judges() {
    let kernel = Kernel::open();
    assert_eq!(
        [naturals(), double()].map(|it| judged(&kernel, &it)),
        [0; 2]
    );
    let [right, wrong, same, apart] = task(NO_LIMIT, |m| {
        let (ty, function, x) = (nat_type(m), function_type(m), m.out().var(0));
        let body = doubled(m, 2, x);
        let (body, mut w) = (lam(m, body), Writer::default());
        let (one, four, five) = (nat(m, 1), nat(m, 4), nat(m, 5));
        let call = doubled(m, 2, one);
        [
            w.def(m, 20, &[], 20, 0, function, Some(body)),
            w.def(m, 21, &[], 21, 0, ty, Some(body)),
            w.judge(m, &[], &[], 2, &[call, four, ty]),
            w.judge(m, &[], &[], 2, &[call, five, ty]),
        ]
    });
    let said = [&right, &wrong, &same, &apart].map(|it| judged(&kernel, it));
    assert_eq!(said, [0, 2, 0, 1]);
    task(NO_LIMIT, |m| {
        m.install(&right).expect("an item");
        let (ty, f, two, eight) = (nat_type(m), def(m, 20), nat(m, 2), nat(m, 8));
        let call = m.out().app(f, &[two]);
        assert!(equal(m, EMPTY, ty, call, eight));
    });
}

#[test]
fn a_char_literal_payload_must_be_one_char() {
    task(NO_LIMIT, |m| {
        let part = |payload: &[u8]| {
            let mut bytes = vec![1, 48, 4, b'c', b'h', b'a', b'r'];
            bytes.push(payload.len() as u8);
            bytes.extend_from_slice(payload);
            bytes
        };
        for bad in [&b"ab"[..], &b""[..], &[0xFF][..], &b"a b"[..]] {
            assert!(m.terms_from(&part(bad), &[0]).is_err(), "{bad:?}");
        }
        for (good, want) in [("a", 'a'), ("\u{e9}", '\u{e9}'), ("\u{1f600}", '\u{1f600}')] {
            let made = m.terms_from(&part(good.as_bytes()), &[0]).expect("a char");
            assert!(matches!(m.terms.node(made[0]), Node::Char(c) if c == want));
        }
    });
}

#[test]
fn bytes_that_are_cut_short_are_no_item() {
    let whole = double();
    for len in 0..whole.len() {
        task(NO_LIMIT, |m| assert!(m.install(&whole[..len]).is_err()));
    }
}

#[test]
fn a_body_that_is_owed_is_a_limit_until_it_is_given() {
    let (session, mut items) = (Session::new(), Items::new());
    let ask = |m: &mut Machine| {
        let (ty, it, zero) = (nat_type(m), def(m, OWED), nat(m, 0));
        m.catch(|m| equal(m, EMPTY, ty, it, zero))
    };
    let mut worker = Worker::new(&session);
    let said = worker.task(&items, NO_LIMIT, ask);
    assert_eq!(said, Err(Stopped::Limit(Limit::Body)));
    items.gift = Some(vec![20, OWED, 1, 12, NAT, 0, 0, 0]);
    assert_eq!(worker.task(&items, NO_LIMIT, ask), Ok(true));
}

/// Whether 2 ^ times is one more than itself, by computing it.
fn long_question(m: &mut Machine, times: usize) -> Result<bool, Stopped> {
    let (ty, one) = (nat_type(m), nat(m, 1));
    let a = doubled(m, times, one);
    let b = suc(m, a);
    m.catch(|m| equal(m, EMPTY, ty, a, b))
}

#[test]
fn steps_and_bytes_unwind_as_limits_and_the_worker_goes_on() {
    let (mut worker, items) = (Worker::new(&Session::new()), Items::new());
    let steps = Limits {
        steps: 1000,
        ..NO_LIMIT
    };
    let bytes = Limits {
        bytes: 1 << 16,
        ..NO_LIMIT
    };
    for (limits, met) in [(steps, Limit::Steps), (bytes, Limit::Bytes)] {
        let said = worker.task(&items, limits, |m| long_question(m, 16));
        assert_eq!(said, Err(Stopped::Limit(met)));
        let said = worker.task(&items, limits, |m| long_question(m, 3));
        assert_eq!(said, Ok(false));
    }
}

#[test]
fn what_is_written_for_each_of_many_terms_is_held() {
    let written = |bytes| {
        task(Limits { bytes, ..NO_LIMIT }, |m| {
            let (ty, zero) = (nat_type(m), nat(m, 0));
            let line = m.out().app(ty, &[zero; 1 << 13]);
            let [r, s] = [Node::Zero, Node::One].map(|it| m.out().mk(it));
            let one = |x, _| m.out().mk(Node::TCoe([r, s, line, x], &[]));
            let all = (0..1 << 8).fold(zero, one);
            let mut w = Writer::default();
            // (questions, and nodes for a tactic, are dropped before the next are written)
            let mut write = |m: &mut Machine| {
                w.judge(m, &[], &[], 0, &[ty, all]);
                Writer::default().term(m, all);
            };
            let met = m.catch(|m| (0..8).for_each(|_| write(m))).err();
            (met, m.cost().1 >> 22)
        })
    };
    // (it stops where the limit is passed, also on the way down)
    assert_eq!(written(1 << 21), (Some(Stopped::Limit(Limit::Bytes)), 1));
    assert!(matches!(written(1 << 25), (None, 2..=4)));
}

#[test]
fn work_within_an_allowance_fails_alone() {
    task(NO_LIMIT, |m| {
        let (ty, one) = (nat_type(m), nat(m, 1));
        let a = doubled(m, 12, one);
        let b = suc(m, a);
        assert_eq!(m.within(100, |m| equal(m, EMPTY, ty, a, b)), None);
        assert!(!equal(m, EMPTY, ty, a, b));
    });
}

#[test]
fn work_for_a_reader_stops_alone_and_once() {
    let limits = Limits {
        steps: 1000,
        ..NO_LIMIT
    };
    task(limits, |m| {
        let ask = |m: &mut Machine, times| {
            let ask = |m: &mut Machine| long_question(m, times).unwrap_or_else(|it| it.go_on());
            antt_values::view::for_a_reader(m, |m| m, ask)
        };
        assert_eq!(ask(m, 3), Ok(false));
        let left = m.meter.left();
        assert_eq!(ask(m, 16), Err(Limit::Steps));
        assert_eq!(m.meter.left(), left);
        assert_eq!(ask(m, 3), Err(Limit::Steps));
        assert_eq!(long_question(m, 4), Ok(false));
    });
}

#[test]
fn the_floor_of_the_stack_unwinds_as_a_limit() {
    let here = 0u8;
    let limits = Limits {
        floor: (&raw const here).addr() - (1 << 19),
        ..NO_LIMIT
    };
    task(limits, |m| {
        let ty = nat_type(m);
        let [shallow, deep] =
            [8, 100_000].map(|n| (0..n).fold(ty, |t, _| m.out().pi(Name(0), t, ty)));
        let mut sort = |t| m.catch(|m| m.sort_in(EMPTY, t).is_ok());
        assert_eq!(sort(deep), Err(Stopped::Limit(Limit::Stack)));
        assert_eq!(sort(shallow), Ok(true));
    });
}

#[test]
fn an_ill_typed_value_breaks_no_further_than_the_catch() {
    task(NO_LIMIT, |m| {
        let zero = nat(m, 0);
        let zero = m.eval_in(EMPTY.env, zero);
        let said = m.catch(|m| m.app(zero, Val::STAR));
        assert_eq!(said.err(), Some(Stopped::Broke));
        assert_eq!(long_question(m, 2), Ok(false));
    });
}

#[test]
fn a_definition_that_is_admitted_is_as_it_would_be_loaded() {
    use antt_values::{Held, globals::Body};
    const NEW: u8 = 13;
    for size in [2, 40] {
        let used = |session: &Session, items: &Items| {
            Worker::new(session).task(items, NO_LIMIT, |m| {
                let (ty, call, twice) = (nat_type(m), def(m, NEW), nat(m, 2 * size));
                assert!(equal(m, EMPTY, ty, call, twice));
                let (d, mut reads) = (m.def_id(NEW.into()), Vec::new());
                let body = m.body_text(d, Held::NONE).expect("a body");
                m.reads_so_far(|what, id| reads.push((what, id)));
                reads.sort_unstable();
                (m.show(body, 1000), m.rank_of(d), reads, m.cost())
            })
        };
        let (admitted, mut items) = (Session::new(), Items::new());
        items.all[2] = Worker::new(&admitted).task(&items, NO_LIMIT, |m| {
            let (ty, n) = (nat_type(m), nat(m, size));
            let body = doubled(m, 1, n);
            m.admit(NEW.into(), 0, 20, ty, Body::Defined(body));
            let part = Writer::default().def(m, NEW.into(), &[], 20, 0, ty, Some(body));
            (NEW, part)
        });
        assert_eq!(used(&admitted, &items), used(&Session::new(), &items));
    }
}

#[test]
fn what_a_body_mentions_is_read_with_its_text_alone() {
    use antt_values::Held;
    const NEW: u8 = 13;
    for size in [2, 40] {
        let (session, mut items) = (Session::new(), Items::new());
        items.bound.push(vec![6, 3, b'n', b'a', b't', NAT]);
        // (on trust, at a type that does not name ℕ)
        items.all[2] = task(NO_LIMIT, |m| {
            let (ty, n) = (def(m, DOUBLE), nat(m, size));
            let part = Writer::default().def(m, NEW.into(), &[], 20, 0, ty, Some(n));
            (NEW, part)
        });
        let reads_the_sort = |text: bool| {
            Worker::new(&session).task(&items, NO_LIMIT, |m| {
                let (d, mut reads) = (m.def_id(NEW.into()), Vec::new());
                assert!(m.unfolds(d, Held::NONE));
                assert!(!text || m.body_text(d, Held::NONE).is_some());
                m.reads_so_far(|what, id| reads.push((what, id as u8)));
                reads.contains(&(4, NAT))
            })
        };
        let asked = [false, true, false];
        assert_eq!(asked.map(reads_the_sort), asked);
    }
}

#[test]
fn the_depth_of_a_context_has_a_limit() {
    Worker::new(&Session::new()).task(&Items::new(), NO_LIMIT, |m| {
        let deep = |m: &mut Machine| {
            let ty = nat_type(m);
            let ty = m.eval_in(EMPTY.env, ty);
            (0..=1 << 20).fold(EMPTY, |cx, _| m.assume(cx, ty).0).depth
        };
        assert_eq!(m.catch(deep), Err(Stopped::Limit(Limit::Ids)));
        assert_eq!((m.felt(), m.felt()), (Some(Limit::Ids), None));
    });
}

#[test]
fn what_is_kept_otherwise_than_it_was_put_is_seen() {
    let (put, mut turned) = (double(), Vec::new());
    // (another constructor, variable, argument, and rank)
    for (at, to) in [(28, 1), (37, 0), (34, 1), (56, 8), (61, 8)] {
        let mut kept = put.clone();
        assert_ne!(std::mem::replace(&mut kept[at], to), to);
        turned.push((kept, false));
    }
    for (kept, holds) in [(put.clone(), true)].into_iter().chain(turned) {
        let mut items = Items::new();
        items.all[1] = (DOUBLE, kept);
        Worker::new(&Session::new()).task(&items, NO_LIMIT, |m| {
            let [ty, body] = m.terms_from(&put[2..], &[1, 14]).expect("terms")[..] else {
                unreachable!()
            };
            let stated = (0, DOUBLE.into(), 0, ty);
            let is_kept = m.definition_is_kept(DOUBLE.into(), Some(stated), Some(body));
            assert_eq!(is_kept, holds);
        });
    }
}

#[test]
fn what_is_made_for_all_tasks_has_a_limit_of_its_own() {
    // data D where c : Type 0 → … → D → … → D, with so many fields of each kind
    let wide = |n: usize| {
        let count = [(2 * n) as u8 | 128, (n >> 6) as u8 | 128, (n >> 13) as u8];
        let head = [2, NAT, 1, 4, 0, 0, 0, 0, 1, 0, 0, 1, 0, 1];
        let (external, recursive) = ([0, 0, 0].repeat(n), [1, 0, 0, 0, 0].repeat(n));
        [&head[..], &count, &external, &recursive, &[0, 0, 0, 0]].concat()
    };
    for (n, ends) in [(100, None), (20_000, Some(Limit::ForAll))] {
        let (mut items, session) = (Items::new(), &Session::new());
        items.all[0] = (NAT, wide(n));
        for steps in [10, u64::MAX] {
            let limits = Limits { steps, ..NO_LIMIT };
            let found = Worker::new(session).task(&items, limits, |m| {
                m.catch(|m| m.within(1000, |m| _ = m.data_id(NAT.into())))
            });
            assert_eq!(
                found,
                ends.map_or(Ok(Some(())), |it| Err(Stopped::Limit(it)))
            );
        }
    }
}
