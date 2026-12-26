//! The shared answers of `query`: a server whose answers the test gives out
//! one by one, so that every order of events can be tried.

use crate::action::{Action, Policy, State};
use crate::query::{Queries, View};
use std::cell::RefCell;
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// Each request waits until the test answers it. A dropped one is cancelled.
#[derive(Clone, Default)]
struct Server(Rc<RefCell<Vec<Request>>>);

struct Request {
    key: u32,
    answer: Option<Result<String, &'static str>>,
    open: bool,
}

struct Open(Server, usize);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.0.borrow_mut()[self.1].open = false;
    }
}

impl Server {
    fn request(&self, key: u32) -> impl Future<Output = Result<String, &'static str>> + use<> {
        let at = self.0.borrow().len();
        self.0.borrow_mut().push(Request { key, answer: None, open: true });
        let open = Open(self.clone(), at);
        poll_fn(move |_| match open.0.0.borrow_mut()[at].answer.take() {
            Some(answer) => Poll::Ready(answer),
            None => Poll::Pending,
        })
    }

    fn answer(&self, at: usize, answer: Result<&str, &'static str>) {
        self.0.borrow_mut()[at].answer = Some(answer.map(str::to_owned));
    }

    /// The keys asked for so far, and whether each request still waits.
    fn log(&self) -> Vec<(u32, bool)> {
        self.0.borrow().iter().map(|request| (request.key, request.open)).collect()
    }
}

type Names = Queries<u32, String, &'static str>;

fn start() -> (Server, Names) {
    let server = Server::default();
    let from = server.clone();
    (server, Queries::new(move |key: &u32| from.request(*key)))
}

fn poll(names: &mut Names) -> bool {
    names.poll(&mut Context::from_waker(Waker::noop()))
}

fn view(value: Option<&str>, error: Option<&'static str>, loading: bool, unconfirmed: bool) -> View<String, &'static str> {
    View { value: value.map(|it| Rc::new(it.to_owned())), error: error.map(Rc::new), loading, unconfirmed }
}

/// Key 1 shown by reader 1, answered with "Ann".
fn loaded() -> (Server, Names) {
    let (server, mut names) = start();
    names.read(&1, 1);
    server.answer(0, Ok("Ann"));
    assert!(poll(&mut names));
    names.take_woken();
    names.read(&1, 1);
    (server, names)
}

#[test]
fn two_readers_of_one_key_make_one_request() {
    let (server, mut names) = start();
    assert_eq!(names.peek(&1), None);
    assert_eq!(names.read(&1, 10), view(None, None, true, false));
    assert_eq!(names.read(&1, 20), view(None, None, true, false));
    names.read(&2, 30);
    assert_eq!(server.log(), [(1, true), (2, true)]);
    assert!(!poll(&mut names));
    server.answer(0, Ok("Ann"));
    assert!(poll(&mut names));
    assert_eq!(names.take_woken(), [10, 20]);
    let (first, second) = (names.read(&1, 10), names.read(&1, 20));
    assert_eq!(first, view(Some("Ann"), None, false, false));
    assert!(Rc::ptr_eq(&first.value.unwrap(), &second.value.unwrap()));
    assert_eq!(names.read(&1, 40).value.unwrap().as_str(), "Ann");
    assert_eq!(server.log().len(), 2);
}

#[test]
fn invalidate_loads_once_for_both_readers_and_keeps_the_old_value_on_screen() {
    let (server, mut names) = loaded();
    names.read(&1, 2);
    names.invalidate(&1);
    assert_eq!(server.log(), [(1, false), (1, true)]);
    assert_eq!(names.take_woken(), [1, 2]);
    for reader in [1, 2] {
        assert_eq!(names.read(&1, reader), view(Some("Ann"), None, true, false));
    }
    server.answer(1, Ok("Bea"));
    assert!(poll(&mut names));
    assert_eq!(names.take_woken(), [1, 2]);
    assert_eq!(names.read(&1, 1), view(Some("Bea"), None, false, false));
    names.invalidate(&9);
    assert_eq!(names.peek(&9), None);
}

#[test]
fn a_load_under_way_is_dropped_by_invalidate_as_it_may_bring_the_old_answer() {
    let (server, mut names) = start();
    names.read(&1, 1);
    server.answer(0, Ok("old"));
    names.invalidate(&1);
    assert_eq!(server.log(), [(1, false), (1, true)]);
    assert!(!poll(&mut names));
    server.answer(1, Ok("new"));
    assert!(poll(&mut names));
    assert_eq!(names.read(&1, 1), view(Some("new"), None, false, false));
}

#[test]
fn a_key_nobody_shows_is_loaded_again_only_when_it_is_read() {
    let (server, mut names) = loaded();
    names.read(&2, 1);
    names.unsubscribe(1);
    // The answer of 1 is kept. The load of 2 is cancelled.
    assert_eq!(server.log(), [(1, false), (2, false)]);
    assert_eq!(names.read(&1, 5), view(Some("Ann"), None, false, false));
    names.leave(&1, 5);
    names.invalidate_where(|key| *key == 1);
    assert_eq!(server.log().len(), 2);
    assert!(names.take_woken().is_empty());
    assert_eq!(names.read(&1, 6), view(Some("Ann"), None, true, false));
    assert_eq!(names.read(&2, 6), view(None, None, true, false));
    assert_eq!(server.log()[2..], [(1, true), (2, true)]);
    names.invalidate_where(|key| *key == 2);
    assert_eq!(server.log()[2..], [(1, true), (2, false), (2, true)]);
}

#[test]
fn a_failed_load_keeps_the_value_and_waits_for_invalidate() {
    let (server, mut names) = loaded();
    names.invalidate(&1);
    server.answer(1, Err("offline"));
    assert!(poll(&mut names));
    assert_eq!(names.read(&1, 1), view(Some("Ann"), Some("offline"), false, false));
    assert_eq!(server.log().len(), 2);
    names.invalidate(&1);
    server.answer(2, Ok("Bea"));
    assert!(poll(&mut names));
    assert_eq!(names.read(&1, 1), view(Some("Bea"), None, false, false));
}

#[test]
fn a_refused_action_brings_the_old_value_back() {
    let (server, mut names) = loaded();
    let to = server.clone();
    let mut rename = Action::new(Policy::Queue, move |_name: &'static str| to.request(100));
    let mut cx = Context::from_waker(Waker::noop());

    let change = names.change(&1, |_| "Bea".to_owned());
    rename.start("Bea");
    assert_eq!(names.take_woken(), [1]);
    assert_eq!(names.read(&1, 1), view(Some("Bea"), None, false, true));
    let change = names.settle(change, rename.state()).expect("the server has not answered");
    assert_eq!(names.peek(&1), Some(view(Some("Bea"), None, false, true)));

    server.answer(1, Err("not allowed"));
    let result = rename.poll(&mut cx).unwrap();
    assert_eq!(*result, State::Failed("not allowed"));
    assert!(names.settle(change, &result).is_none());
    assert_eq!(names.take_woken(), [1]);
    assert_eq!(names.read(&1, 1), view(Some("Ann"), None, false, false));
    assert_eq!(server.log(), [(1, false), (100, false)]);
}

#[test]
fn an_accepted_change_stays_until_the_next_answer() {
    let (server, mut names) = loaded();
    let change = names.change(&1, |_| "Bea".to_owned());
    assert!(names.settle(change, &State::<(), ()>::Done(())).is_none());
    assert_eq!(names.read(&1, 1), view(Some("Bea"), None, true, false));
    // A failed load knows nothing about the change, so it stays.
    server.answer(1, Err("offline"));
    assert!(poll(&mut names));
    assert_eq!(names.read(&1, 1), view(Some("Bea"), Some("offline"), false, false));
    names.invalidate(&1);
    // The server's spelling wins over the guess.
    server.answer(2, Ok("BEA"));
    assert!(poll(&mut names));
    assert_eq!(names.read(&1, 1), view(Some("BEA"), None, false, false));
}

#[test]
fn a_refused_change_leaves_the_others_and_a_newer_answer() {
    let (server, mut names) = loaded();
    let first = names.change(&1, |name| format!("{name} Lee"));
    let second = names.change(&1, |name| format!("{name}!"));
    assert_eq!(names.read(&1, 1), view(Some("Ann Lee!"), None, false, true));
    names.invalidate(&1);
    server.answer(1, Ok("Bea"));
    assert!(poll(&mut names));
    assert_eq!(names.read(&1, 1), view(Some("Bea Lee!"), None, false, true));
    assert!(names.refuse(first));
    assert_eq!(names.read(&1, 1), view(Some("Bea!"), None, false, true));
    assert!(names.refuse(second));
    assert_eq!(names.read(&1, 1), view(Some("Bea"), None, false, false));

    let mut others = loaded().1;
    let foreign = others.change(&1, |_| "Eve".to_owned());
    let own = names.change(&1, |_| "Cat".to_owned());
    assert!(!names.refuse(foreign));
    assert_eq!(names.peek(&1), Some(view(Some("Cat"), None, false, true)));
    assert!(names.refuse(own));
}

#[test]
fn a_change_made_before_the_answer_is_shown_on_it() {
    let (server, mut names) = start();
    let change = names.change(&1, |name| format!("{name}!"));
    assert_eq!(names.read(&1, 1), view(None, None, true, true));
    server.answer(0, Ok("Ann"));
    assert!(poll(&mut names));
    assert_eq!(names.read(&1, 1), view(Some("Ann!"), None, false, true));
    assert!(names.refuse(change));
}

#[test]
fn only_unused_answers_are_forgotten() {
    let (server, mut names) = loaded();
    let change = names.change(&2, |name| name.clone());
    names.read(&3, 3);
    names.leave(&3, 3);
    assert_eq!(names.forget_unused(), 1);
    assert_eq!(names.peek(&3), None);
    assert!(names.peek(&1).is_some());
    assert!(names.refuse(change));
    assert_eq!(names.forget_unused(), 1);
    names.unsubscribe(1);
    assert_eq!(names.forget_unused(), 1);
    names.read(&1, 1);
    assert_eq!(server.log().last(), Some(&(1, true)));
}

#[test]
fn a_reader_that_left_is_not_woken_and_unmount_cancels_the_loads() {
    let (server, mut names) = loaded();
    names.read(&1, 2);
    names.leave(&1, 1);
    names.invalidate(&1);
    assert_eq!(names.take_woken(), [2]);
    names.unsubscribe(2);
    assert_eq!(server.log(), [(1, false), (1, false)]);
    names.read(&1, 3);
    drop(names);
    assert_eq!(server.log()[2], (1, false));
}
