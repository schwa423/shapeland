// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`for_each_range`]'s slices, with work that says which thread ran which
//! item, that makes every thread take a range, or that panics: what the
//! renderer's own calls cannot show (`tests/trace_sites.rs` has those).
//!
//! Each test holds the recorder's test lock while its session lives. The
//! crate's other unit tests run beside it without the lock and may record,
//! so a test reads only the tracks of the threads it named itself.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use spinext_trace::{Drained, Session, Slice, Value, clock, test_lock};

use super::for_each_range;

/// The calling thread's track, and the tracks of a test's pool.
const CALLER: &str = "ranges test caller";
const WORKERS: [&str; 3] = [
    "ranges test worker 0",
    "ranges test worker 1",
    "ranges test worker 2",
];

/// The slices a thread's buffer holds: more than any test has items, so
/// that a slice an item is counted, not dropped.
const EVENTS: usize = 1 << 13;

/// How long threads may take to meet: a deadline for a stuck test.
const DEADLINE: Duration = Duration::from_secs(60);

/// A recorded range.
#[derive(Clone, Debug)]
struct Range {
    /// The thread: a worker's index, or `None` for the caller.
    worker: Option<usize>,
    first: usize,
    items: usize,
    start_ns: u64,
    end_ns: u64,
}

impl Range {
    fn holds(&self, item: usize) -> bool {
        (self.first..self.first + self.items).contains(&item)
    }
}

fn range(worker: Option<usize>, s: &Slice) -> Range {
    assert_eq!((s.name, s.cat), ("range", "simd"));
    let [("first", Value::U64(first)), ("items", Value::U64(items))] = s.args[..] else {
        panic!("the arguments of a range: {:?}", s.args);
    };
    assert!(items >= 1, "a range without items: {s:?}");
    Range {
        worker,
        first: first as usize,
        items: items as usize,
        start_ns: s.start_ns,
        end_ns: s.start_ns + s.dur_ns,
    }
}

/// The ranges on the test's own tracks. On a track, one ends before the
/// next starts: a thread runs one at a time.
fn ranges(d: &Drained) -> Vec<Range> {
    let mut out = Vec::new();
    for t in &d.tracks {
        let worker = WORKERS.iter().position(|w| *w == t.name);
        if worker.is_none() && t.name != CALLER {
            continue;
        }
        let mut of: Vec<Range> = t.slices.iter().map(|s| range(worker, s)).collect();
        // The clock has ticks of 42 ns: a range may take none.
        of.sort_by_key(|r| (r.start_ns, r.end_ns));
        for pair in of.windows(2) {
            assert!(
                pair[0].end_ns <= pair[1].start_ns,
                "two ranges at once on {}: {pair:?}",
                t.name
            );
        }
        out.extend(of);
    }
    out
}

/// Runs `f` with a pool of `n` threads (none for 1), each worker's track
/// named, while recording, or not with `on` false; the ranges recorded.
fn recorded(n: usize, on: bool, f: impl FnOnce(Option<&rayon::ThreadPool>)) -> Vec<Range> {
    let _lock = test_lock();
    let session = Session::start(EVENTS).unwrap();
    Session::name_thread(CALLER);
    // After the session's start, so that the workers' names take.
    let pool = (n > 1).then(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .start_handler(|k| Session::name_thread(WORKERS[k]))
            .build()
            .expect("a pool")
    });
    session.record(on);
    f(pool.as_ref());
    session.record(false);
    let out = ranges(&session.drain());
    for r in &out {
        assert_eq!(r.worker.is_some(), n > 1, "{n} threads: {r:?}");
    }
    out
}

/// `of` in the order of their items, sharing none.
fn disjoint(mut of: Vec<Range>, what: &str) -> Vec<Range> {
    of.sort_by_key(|r| r.first);
    for pair in of.windows(2) {
        assert!(
            pair[0].first + pair[0].items <= pair[1].first,
            "{what}: two ranges share an item: {pair:?}"
        );
    }
    of
}

/// `of` holds each of `len` items once.
#[track_caller]
fn assert_covers(of: Vec<Range>, len: usize, what: &str) {
    let mut next = 0;
    for r in disjoint(of, what) {
        assert_eq!(r.first, next, "{what}: items {next} on are in no range");
        next += r.items;
    }
    assert_eq!(next, len, "{what}: the items the ranges hold");
}

/// Where the threads of a pool meet, once each.
struct Meeting {
    came: Vec<AtomicBool>,
    here: AtomicUsize,
}

impl Meeting {
    fn of(n: usize) -> Meeting {
        Meeting {
            came: (0..n).map(|_| AtomicBool::new(false)).collect(),
            here: AtomicUsize::new(0),
        }
    }

    /// At worker `k`'s first call, waits until every worker has called.
    fn wait(&self, k: usize) {
        if self.came[k].swap(true, Ordering::SeqCst) {
            return;
        }
        self.here.fetch_add(1, Ordering::SeqCst);
        let start = Instant::now();
        while self.here.load(Ordering::SeqCst) < self.came.len() {
            assert!(start.elapsed() < DEADLINE, "a worker took no range");
            std::thread::yield_now();
        }
    }
}

/// At 1, 2 and 3 threads, every one of which is made to take a range: each
/// item was run by the thread whose track has the one range that holds it,
/// and while that range was open.
///
/// Fails for a range recorded on the calling thread; one whose guard is
/// made on one thread and dropped on another; `first` or `items` of
/// another range; a slice made after its work or ended before it.
#[test]
fn each_thread_records_the_ranges_it_ran() {
    const ITEMS: usize = 48;
    for n in [1, 2, 3] {
        let ran = Mutex::new(Vec::new());
        let meeting = Meeting::of(n);
        let of = recorded(n, true, |pool| {
            for_each_range((0..ITEMS).collect(), pool, |item: usize| {
                let worker = rayon::current_thread_index();
                if let Some(k) = worker {
                    meeting.wait(k);
                }
                ran.lock().unwrap().push((item, worker, clock::now()));
            });
        });
        let ran = ran.into_inner().unwrap();
        assert_eq!(ran.len(), ITEMS);
        for (item, worker, at) in ran {
            let holding: Vec<&Range> = of.iter().filter(|r| r.holds(item)).collect();
            let [r] = holding[..] else {
                panic!("{n} threads: item {item} is in {holding:?}");
            };
            assert_eq!(r.worker, worker, "{n} threads: item {item}, {r:?}");
            assert!(
                (r.start_ns..=r.end_ns).contains(&at),
                "{n} threads: item {item} ran at {at}, outside {r:?}"
            );
        }
        for k in 0..n {
            let track = (n > 1).then_some(k);
            assert!(of.iter().any(|r| r.worker == track), "{n} threads: {k}");
        }
        assert_covers(of, ITEMS, &format!("{n} threads"));
    }
}

/// The ranges hold every item once for a few and for many items; without
/// items there is no range.
///
/// Fails for the last item left out when the items do not divide evenly;
/// a range that also counts the next one's first item; an empty slice for
/// an empty call.
#[test]
fn the_ranges_hold_every_item_once() {
    for n in [1, 2, 3] {
        for len in [0, 1, 2, 3, 7, 50, 257] {
            let of = recorded(n, true, |pool| {
                for_each_range(vec![(); len], pool, |()| {});
            });
            let what = format!("{n} threads, {len} items");
            assert_eq!(of.is_empty(), len == 0, "{what}: {of:?}");
            assert_covers(of, len, &what);
        }
    }
}

/// The slices are the ranges', not the items': one without a pool,
/// whatever the items; with one, far fewer than 4096 items have (rayon
/// makes about 4 at 2 and 3 threads, and some for each theft).
///
/// Fails for a slice an item.
#[test]
fn slices_do_not_follow_the_items() {
    const ITEMS: usize = 4096;
    for n in [1, 2, 3] {
        let of = recorded(n, true, |pool| {
            for_each_range(vec![(); ITEMS], pool, |()| {});
        });
        let most = if n == 1 { 1 } else { ITEMS / 4 };
        assert!(
            (1..=most).contains(&of.len()),
            "{n} threads: {} slices",
            of.len()
        );
    }
}

/// Work that panics in its first, a middle or its last item: the panic
/// comes out with its payload, the range that held the item has its slice,
/// all of the call's slices have ended by then, and the next call on the
/// same threads records its own whole.
///
/// Fails for a slice written only after the work returned; one that stays
/// open and ends after a later one (two at once on a track).
#[test]
fn a_panic_ends_its_range() {
    const ITEMS: usize = 40;
    for n in [1, 2, 3] {
        for at in [0, 17, ITEMS - 1] {
            let what = format!("{n} threads, a panic in item {at}");
            let mut between = 0;
            let of = recorded(n, true, |pool| {
                let payload = catch_unwind(AssertUnwindSafe(|| {
                    for_each_range((0..ITEMS).collect(), pool, |item: usize| {
                        assert!(item != at, "item {item}");
                    });
                }))
                .expect_err("the panic comes out");
                let text = payload.downcast_ref::<String>().expect("its payload");
                assert_eq!(*text, format!("item {at}"));
                between = clock::now();
                for_each_range(vec![(); ITEMS], pool, |()| {});
            });
            let (first, second): (Vec<Range>, Vec<Range>) =
                of.into_iter().partition(|r| r.start_ns < between);
            assert!(first.iter().all(|r| r.end_ns <= between), "{what}: open");
            let first = disjoint(first, &what);
            assert!(
                first.iter().any(|r| r.holds(at)),
                "{what}: its range has no slice: {first:?}"
            );
            assert_covers(second, ITEMS, &format!("{what}, the next call"));
        }
    }
}

/// Every item is run once whether a trace is recorded or not, and in a
/// session that does not record nothing is recorded.
///
/// Fails for a slice made without asking whether to record; items lost to
/// the tracing.
#[test]
fn every_item_runs_and_nothing_is_recorded_unless_recording() {
    const ITEMS: usize = 100;
    for n in [1, 2, 3] {
        for on in [false, true] {
            let runs: Vec<AtomicUsize> = (0..ITEMS).map(|_| AtomicUsize::new(0)).collect();
            let of = recorded(n, on, |pool| {
                for_each_range((0..ITEMS).collect(), pool, |item: usize| {
                    runs[item].fetch_add(1, Ordering::Relaxed);
                });
            });
            assert!(runs.iter().all(|r| r.load(Ordering::Relaxed) == 1));
            assert!(on || of.is_empty(), "{n} threads, not recording: {of:?}");
        }
    }
}
