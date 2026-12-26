# cloud-jobs

Jobs that a cloud keeps or starts, for apps that run on more than one machine
or not all the time ([#1426](https://github.com/openrattleorg/rattle/issues/1426)).
Jobs and schedules inside one server are in [`jobs`](../jobs/README.md).

- `sqs` sends jobs to a queue of Amazon SQS, and runs those that are in it.
- `schedule` checks that a request to run a job on a schedule comes from
  Google Cloud Scheduler.

## Read this first

This is plain Rust, **tested and not proved**, and it has had **no outside
review**. It was **never run against a real service**: the tests have a queue
of their own that does what the documentation says, and tokens signed with a
key of their own.

## A queue

```rust
let queue = Queue::new("https://sqs.eu-central-1.amazonaws.com/123456789012/mail", "eu-central-1", Keys::from_env()?, roots)?;
queue.send("welcome 42", Duration::ZERO)?;

// On a thread, or on another machine:
while !stop() {
    match queue.work(Duration::from_secs(20), &done, |job| send_mail(&job.body)) {
        Ok(_) => {}
        Err(error) => { log(&error); std::thread::sleep(Duration::from_secs(5)); }
    }
}
```

`done` remembers which jobs were done (the trait `Once`): a table in a
database, or `Recent` with one machine only.

## A schedule

Make the schedule in Google Cloud with an HTTP target, "Add OIDC token", a
service account, and the address of the job as the audience. Then:

```rust
let caller = Caller { audience: "https://app.example/tasks/daily", account: "113774264463038321964" };
match schedule::check(&request, &keys, now, &caller) {
    Ok(run) => { /* run the job; `run` is the same when it is asked for again */ }
    Err(forged) => { /* answer 401 */ }
}
```

`keys` are the ones at `schedule::KEYS`, read with `KeySet::from_json`.
`account` is the unique id of the service account, not its email address.

The scheduler of AWS can put a message into an SQS queue itself. Such a job
needs no address that anyone can reach: the policy of the queue says who may
send, and `sqs` runs it like any other.

## The properties it keeps

Tested in `src/tests.rs`:

- a job leaves the queue only after it succeeded, or if it was done before;
- one that fails or panics comes back after 10 seconds, then 20, then 40, up
  to an hour;
- one whose machine stops in the middle comes back after `hold`, five minutes
  if nothing else is said;
- one that the queue delivers twice runs once, as far as `Once` remembers. If
  `Once` cannot say, the job waits;
- a scheduled call needs a token that Google signed, for this address, for this
  service account and for now. The `X-CloudScheduler` fields alone, which anyone
  can send, are not enough;
- neither a job nor a key of the account is in `Debug` output or in an error.

## Limits

- A job can still run twice: when its machine stops after the job and before
  `Once` knows, when it takes longer than `hold` (`Queue::keep` gives it more
  time), or when it was sent twice because the answer to the first was lost.
- A job that always fails comes back until the queue drops it. Set a dead-letter
  queue there.
- Standard queues only, no first-in-first-out ones. One job for each request.
- A token of the scheduler is good for up to an hour, for whoever has it.
- Queues of other clouds, and schedules that send another kind of proof, are
  not here.
