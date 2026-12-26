use crate::{system_clock, Cron, CronError, Job, Queue, Scheduler};
use datetime::calendar::Date;
use datetime::zone::{Offset, Zone};
use datetime::DateTime;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn utc() -> Zone {
    Zone::fixed("UTC", Offset::UTC)
}

fn york() -> Zone {
    Zone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap()
}

/// Seconds since the epoch of a wall-clock time in a fixed offset.
fn at(y: i64, mo: u32, d: u32, h: u32, mi: u32, offset_hours: i32) -> i64 {
    DateTime::new(Date::new(y, mo, d).unwrap(), h, mi, 0, 0, Offset::east(offset_hours * 3600).unwrap()).unwrap().unix()
}

/// The slow way: every minute after `t`, for `days`, by its wall-clock
/// time, keeping the first of two minutes with the same wall-clock time.
fn scan(cron: &Cron, t: i64, zone: &Zone, days: i64) -> Option<i64> {
    let mut seen = std::collections::HashSet::new();
    let start = t.div_euclid(60) * 60 - 2 * 86_400;
    for minute in (start..t + days * 86_400).step_by(60) {
        let local = DateTime::in_zone(minute, 0, zone).unwrap();
        let (h, m, _) = local.time();
        let wall = (local.date().days(), h, m);
        let first = seen.insert(wall);
        if minute > t && first && cron.matches(local.date(), h, m) {
            return Some(minute);
        }
    }
    None
}

#[test]
fn cron_times_are_read_and_the_next_one_found_in_a_zone() {
    let cron = |text: &str| Cron::parse(text).unwrap();
    let next = |text: &str, t: i64, zone: &Zone| cron(text).next_after(t, zone);

    // Steps, ranges and names; a weekday name and its number are the same.
    let work = cron("*/15 9-17 * * mon-fri");
    assert_eq!(work, cron("0,15,30,45 9-17 * * 1-5"));
    // 2024-03-08 is a Friday: after 17:45 comes Monday 09:00.
    assert_eq!(work.next_after(at(2024, 3, 8, 17, 40, 0), &utc()), Some(at(2024, 3, 8, 17, 45, 0)));
    assert_eq!(work.next_after(at(2024, 3, 8, 17, 45, 0), &utc()), Some(at(2024, 3, 11, 9, 0, 0)));
    // The next time is after `t`, never at it, and on a whole minute.
    assert_eq!(next("* * * * *", at(2024, 1, 1, 0, 0, 0), &utc()), Some(at(2024, 1, 1, 0, 1, 0)));
    assert_eq!(next("* * * * *", at(2024, 1, 1, 0, 0, 0) + 59, &utc()), Some(at(2024, 1, 1, 0, 1, 0)));
    // Sunday is 0 or 7; `a/n` runs to the end of the range.
    assert_eq!(cron("0 0 * * 7"), cron("0 0 * * sun"));
    assert_eq!(cron("5/20 * * * *"), cron("5,25,45 * * * *"));
    assert_eq!(cron("@daily"), cron("0 0 * * *"));
    assert_eq!(cron("@weekly"), cron("0 0 * * 0"));
    // 29 February: the next one is four years on, or eight across 2100.
    assert_eq!(next("0 0 29 feb *", at(2024, 3, 1, 0, 0, 0), &utc()), Some(at(2028, 2, 29, 0, 0, 0)));
    assert_eq!(next("0 0 29 2 *", at(2096, 3, 1, 0, 0, 0), &utc()), Some(at(2104, 2, 29, 0, 0, 0)));
    // Both days given: either matches. 2024-06-01 is a Saturday, the
    // first Monday is the 3rd, and the 13th is a Thursday.
    let either = cron("0 12 13 * mon");
    assert_eq!(either.next_after(at(2024, 6, 1, 0, 0, 0), &utc()), Some(at(2024, 6, 3, 12, 0, 0)));
    assert_eq!(either.next_after(at(2024, 6, 10, 12, 0, 0), &utc()), Some(at(2024, 6, 13, 12, 0, 0)));
    // A day of the month starting with `*` is not "given": both must match
    // (odd days and Mondays: the 10th is even, so the 17th).
    assert_eq!(next("0 12 */2 * mon", at(2024, 6, 3, 12, 0, 0), &utc()), Some(at(2024, 6, 17, 12, 0, 0)));

    // In New York: 02:30 does not happen on 2024-03-10, so that day has
    // none; 01:30 happens twice on 2024-11-03 and runs the first time.
    let york = york();
    assert_eq!(next("30 2 * * *", at(2024, 3, 9, 3, 0, -5), &york), Some(at(2024, 3, 11, 2, 30, -4)));
    assert_eq!(next("30 1 * * *", at(2024, 11, 3, 0, 0, -4), &york), Some(at(2024, 11, 3, 1, 30, -4)));
    assert_eq!(next("30 1 * * *", at(2024, 11, 3, 1, 30, -4), &york), Some(at(2024, 11, 4, 1, 30, -5)));
    // An hour after the change is not skipped by the jump to the next hour.
    assert_eq!(next("0 3 * * *", at(2024, 3, 10, 1, 59, -5), &york), Some(at(2024, 3, 10, 3, 0, -4)));
    // A change at 00:30: the jump from 00:00 to the next hour stops at the
    // change, so 01:45 (new time) that same night is not passed over.
    let odd = Zone::posix("XXX0YYY,M3.5.0/0:30,M10.5.0/1:30").unwrap();
    assert_eq!(next("45 1 * * *", at(2024, 3, 30, 23, 0, 0), &odd), Some(at(2024, 3, 31, 1, 45, 1)));
    let india = Zone::posix("IST-5:30").unwrap();
    assert_eq!(next("0 9 * * *", at(2024, 1, 1, 0, 0, 0), &india), Some(at(2024, 1, 1, 3, 30, 0)));

    // Against the slow way, across both changes of 2024 in New York.
    let texts = ["*/7 * * * *", "30 1 * * *", "0 2 * * *", "15 */5 * * sat,sun", "0 0 1,15 * *", "59 23 * * *", "0 1-3 * 3,11 *"];
    for text in texts {
        let cron = cron(text);
        for start in [at(2024, 3, 9, 22, 0, -5), at(2024, 11, 2, 23, 0, -4), at(2024, 3, 10, 1, 58, -5), at(2024, 11, 3, 1, 0, -5)] {
            for step in 0..40 {
                let t = start + step * 397;
                assert_eq!(cron.next_after(t, &york), scan(&cron, t, &york, 40), "{text} after {t}");
            }
        }
    }

    // Refused: field counts, values out of range, bad steps and names,
    // and dates that never come.
    for (text, error) in [
        ("* * * *", CronError::Fields(4)),
        ("* * * * * *", CronError::Fields(6)),
        ("@reboot", CronError::Fields(1)),
        ("60 * * * *", CronError::Field("minute")),
        ("* 24 * * *", CronError::Field("hour")),
        ("* * 0 * *", CronError::Field("day")),
        ("* * 32 * *", CronError::Field("day")),
        ("* * * 13 *", CronError::Field("month")),
        ("* * * * 8", CronError::Field("weekday")),
        ("*/0 * * * *", CronError::Field("minute")),
        ("5-1 * * * *", CronError::Field("minute")),
        ("1,,2 * * * *", CronError::Field("minute")),
        ("+5 * * * *", CronError::Field("minute")),
        ("* * * june *", CronError::Field("month")),
        ("* * * * monday", CronError::Field("weekday")),
        ("0 0 30 2 *", CronError::Never),
        ("0 0 31 4,6,9,11 *", CronError::Never),
    ] {
        assert_eq!(Cron::parse(text), Err(error), "{text}");
    }
    // Given the weekday too, 30 February is no longer a problem.
    assert!(Cron::parse("0 0 30 2 mon").is_ok());
}

#[test]
fn cron_finds_the_next_wall_minute_with_a_second_offset() {
    let cron = Cron::parse("* * * * *").unwrap();
    for (offset, first) in [(30, 30), (-45, 45)] {
        let zone = Zone::fixed("Local mean time", Offset::east(offset).unwrap());
        assert_eq!(cron.next_after(0, &zone), Some(first));
        assert_eq!(cron.next_after(first - 1, &zone), Some(first));
        assert_eq!(cron.next_after(first, &zone), Some(first + 60));
    }
}

#[test]
fn a_queue_retries_failures_with_doubling_waits_and_shuts_down_gracefully() {
    let queue = Queue::new(3);
    let ran = Arc::new(AtomicU32::new(0));
    for n in 0..50 {
        let ran = Arc::clone(&ran);
        queue.push(Job::new(&format!("job {n}"), move |_| {
            ran.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }))
        .map_err(|_| ())
        .unwrap();
    }

    // Fails three times, then succeeds: its tries come after 20 ms, 40 ms
    // and 80 ms.
    let times = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&times);
    let flaky = Job::new("flaky", move |try_number| {
        seen.lock().unwrap().push((try_number, Instant::now()));
        if try_number < 4 { Err(format!("try {try_number}")) } else { Ok(()) }
    });
    queue.push(flaky.tries(5).backoff(Duration::from_millis(20))).map_err(|_| ()).unwrap();
    // Always fails, and once panics: kept with every error after 3 tries.
    let broken = Job::new("broken", |try_number| match try_number {
        2 => panic!("try two"),
        _ => Err(format!("try {try_number}")),
    });
    queue.push(broken.tries(3).backoff(Duration::from_millis(1))).map_err(|_| ()).unwrap();

    queue.wait_idle();
    assert_eq!(ran.load(Ordering::SeqCst), 50);
    assert_eq!(queue.done(), 51);
    let failed = queue.take_failed();
    assert_eq!(failed.len(), 1);
    assert_eq!((failed[0].name.as_str(), &failed[0].errors[..]), ("broken", &["try 1".to_string(), "panicked: try two".into(), "try 3".into()][..]));
    assert!(queue.take_failed().is_empty());
    let times = times.lock().unwrap();
    assert_eq!(times.iter().map(|t| t.0).collect::<Vec<_>>(), [1, 2, 3, 4]);
    assert!(times[1].1 - times[0].1 >= Duration::from_millis(20));
    assert!(times[2].1 - times[1].1 >= Duration::from_millis(40));
    assert!(times[3].1 - times[2].1 >= Duration::from_millis(80));

    // Shutting down: the running job finishes, the waiting ones come back
    // in order, the retry waiting for its next try too, and new ones are
    // refused.
    let queue = Queue::new(1);
    let (started, release) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (s, r) = (Arc::clone(&started), Arc::clone(&release));
    queue.push(Job::new("slow", move |_| {
        s.store(1, Ordering::SeqCst);
        while r.load(Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }
        Ok(())
    }))
    .map_err(|_| ())
    .unwrap();
    while started.load(Ordering::SeqCst) == 0 {
        std::thread::yield_now();
    }
    for name in ["second", "third"] {
        queue.push(Job::new(name, |_| Ok(()))).map_err(|_| ()).unwrap();
    }
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        release.store(1, Ordering::SeqCst);
    });
    assert_eq!(queue.shutdown(), ["second", "third"]);
    releaser.join().unwrap();
    assert_eq!(queue.done(), 1);
    assert!(queue.push(Job::new("late", |_| Ok(()))).is_err());

    let queue = Queue::new(1);
    let tried = Arc::new(AtomicU32::new(0));
    let t = Arc::clone(&tried);
    let again = Job::new("again", move |_| {
        t.fetch_add(1, Ordering::SeqCst);
        Err("no".into())
    });
    queue.push(again.tries(2).backoff(Duration::from_secs(60))).map_err(|_| ()).unwrap();
    while tried.load(Ordering::SeqCst) == 0 {
        std::thread::yield_now();
    }
    assert_eq!(queue.shutdown(), ["again"]);
    assert!(queue.take_failed().is_empty());
}

static CLOCK: AtomicI64 = AtomicI64::new(0);

#[test]
fn a_scheduler_hands_each_due_task_to_the_queue_once() {
    let york = york();
    let start = at(2024, 3, 8, 23, 50, -5);
    let mut scheduler = Scheduler::new(york);
    let job = |name: &'static str| move || Job::new(name, |_| Ok(()));
    scheduler.add(Cron::parse("0 0 * * *").unwrap(), start, job("midnight"));
    scheduler.add(Cron::parse("*/5 * * * *").unwrap(), start, job("five"));
    scheduler.add(Cron::parse("0 9 * * mon").unwrap(), start, job("monday"));
    let names = |jobs: Vec<Job>| jobs.iter().map(|j| j.name().to_string()).collect::<Vec<_>>();

    assert_eq!(scheduler.next(), Some(at(2024, 3, 8, 23, 55, -5)));
    assert!(scheduler.due(start).is_empty());
    assert_eq!(names(scheduler.due(at(2024, 3, 8, 23, 55, -5))), ["five"]);
    assert!(scheduler.due(at(2024, 3, 8, 23, 59, -5)).is_empty());
    // Both at midnight, in the order they were added.
    assert_eq!(names(scheduler.due(at(2024, 3, 9, 0, 0, -5))), ["midnight", "five"]);
    // Asleep past many times: each due task runs once, then waits for its
    // next time after now.
    assert_eq!(names(scheduler.due(at(2024, 3, 11, 9, 3, -4))), ["midnight", "five", "monday"]);
    assert_eq!(scheduler.next(), Some(at(2024, 3, 11, 9, 5, -4)));

    // On a thread, with a clock the test moves.
    let queue = Arc::new(Queue::new(1));
    let count = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&count);
    CLOCK.store(at(2024, 1, 1, 11, 59, 0) + 30, Ordering::SeqCst);
    let mut scheduler = Scheduler::new(utc());
    scheduler.add(Cron::parse("0 12 * * *").unwrap(), CLOCK.load(Ordering::SeqCst), move || {
        let counted = Arc::clone(&counted);
        Job::new("noon", move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    });
    let mut running = scheduler.spawn(Arc::clone(&queue), || CLOCK.load(Ordering::SeqCst));
    CLOCK.store(at(2024, 1, 1, 12, 0, 0) + 1, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(10);
    while count.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(1500));
    running.stop();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(system_clock() > at(2026, 1, 1, 0, 0, 0));
}

#[test]
fn cron_seconds_are_opt_in_and_use_the_same_field_rules() {
    assert_eq!(Cron::parse("17 * * * * *"), Err(CronError::Fields(6)));
    assert_eq!(Cron::parse_with_seconds("* * * * *"), Err(CronError::Fields(5)));
    assert_eq!(Cron::parse_with_seconds("60 * * * * *"), Err(CronError::Field("second")));
    assert_eq!(Cron::parse_with_seconds("*/0 * * * * *"), Err(CronError::Field("second")));
    assert_eq!(Cron::parse_with_seconds("17 0 0 30 2 *"), Err(CronError::Never));
    assert_eq!(Cron::parse_with_seconds("0 * * * * *").unwrap(), Cron::parse("* * * * *").unwrap());
}

#[test]
fn due_agrees_with_a_second_by_second_scan_across_clock_changes() {
    let fixed = Zone::fixed("Local mean time", Offset::east(43).unwrap());
    for (zone, start) in [
        (fixed, at(2024, 1, 1, 0, 0, 0)),
        (york(), at(2024, 3, 10, 0, 0, -5)),
        (york(), at(2024, 11, 3, 0, 0, -4)),
    ] {
        let cron = Cron::parse_with_seconds("2,10-30/10,59 0,58-59 0-3 * * *").unwrap();
        let mut scheduler = Scheduler::new(zone.clone());
        scheduler.add(cron, start - 1, || Job::new("seconds", |_| Ok(())));
        let mut seen = std::collections::HashSet::new();
        for t in start..start + 86_400 {
            let local = DateTime::in_zone(t, 0, &zone).unwrap();
            let (hour, minute, second) = local.time();
            let first = seen.insert((local.date().days(), hour, minute, second));
            let expected = first && hour <= 3 && [0, 58, 59].contains(&minute)
                && [2, 10, 20, 30, 59].contains(&second);
            assert_eq!(scheduler.due(t).len(), usize::from(expected), "at {t}");
            if expected {
                assert!(scheduler.due(t).is_empty(), "already ran at {t}");
            }
        }
    }
}
