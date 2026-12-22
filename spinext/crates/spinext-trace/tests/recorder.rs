// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The recorder's contract (design/021, sections 2, 3 and 6; row t1a of
//! "Steps"), every host. Each test that starts a session holds the
//! crate's test lock and asserts only on tracks of threads it named (or
//! that it made and joined). Times are asserted by order and by loose
//! bounds.
//!
//! The global allocator counts the allocations of a thread while that
//! thread's switch is on ([`allocations`]).

// Clippy reports the two cells below, which are `const`, when it checks
// for Android (another expansion of the macro).
#![allow(clippy::missing_const_for_thread_local)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

use spinext_trace::{
    Busy, Counter, Drained, Session, Slice, Track, Value, clock, counter, scope, span, test_lock,
    track_slice,
};

struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

fn tally() {
    if COUNTING.with(Cell::get) {
        COUNT.with(|c| c.set(c.get() + 1));
    }
}

// SAFETY: every call goes to the system allocator unchanged; the counts
// are thread-local cells without a destructor, so they allocate nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        tally();
        // SAFETY: the caller's contract is `System`'s.
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        tally();
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        tally();
        // SAFETY: as above.
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The allocations this thread makes in `f`.
fn allocations(f: impl FnOnce()) -> u64 {
    COUNT.with(|c| c.set(0));
    COUNTING.with(|c| c.set(true));
    f();
    COUNTING.with(|c| c.set(false));
    COUNT.with(Cell::get)
}

/// Waits until the clock has moved, so that two events around a call
/// have different times.
fn tick() {
    let t = Instant::now();
    while t.elapsed().as_nanos() < 2_000 {
        std::hint::spin_loop();
    }
}

fn track<'a>(d: &'a Drained, name: &str) -> &'a [Slice] {
    let mut of = d.tracks.iter().filter(|t| t.name == name);
    let t = of.next().unwrap_or_else(|| panic!("no track {name}"));
    assert!(of.next().is_none(), "two tracks {name}");
    &t.slices
}

fn end(s: &Slice) -> u64 {
    s.start_ns + s.dur_ns
}

fn inside(child: &Slice, parent: &Slice) -> bool {
    parent.start_ns <= child.start_ns && end(child) <= end(parent)
}

/// Slices nest by guard order: `scope!` and `span!` three deep and a
/// second child, each inside its parent, the siblings apart; drained
/// parents first; the category is this package's; arguments in order, one
/// given later and one of each kind among them.
#[test]
#[ignore = "t1"]
fn slices_nest_by_guard_order() {
    let _lock = test_lock();
    let session = Session::start(64).unwrap();
    Session::name_thread("nest");
    session.record(true);
    {
        scope!("outer", n = 3u32, by = "static");
        tick();
        {
            let mut mid = span!("mid", f = 0.5f64);
            tick();
            {
                scope!("inner");
                tick();
            }
            tick();
            mid.arg("late", -7i32);
        }
        tick();
        {
            scope!("second");
            tick();
        }
        tick();
    }
    session.record(false);
    let d = session.drain();
    let s = track(&d, "nest");
    let names: Vec<_> = s.iter().map(|s| s.name).collect();
    assert_eq!(names, ["outer", "mid", "inner", "second"]);
    let [outer, mid, inner, second] = s else {
        unreachable!()
    };
    assert!(inside(mid, outer) && inside(inner, mid) && inside(second, outer));
    assert!(end(mid) <= second.start_ns);
    assert!(inner.dur_ns >= 2_000 && mid.dur_ns > inner.dur_ns && outer.dur_ns > mid.dur_ns);
    assert_eq!(
        outer.args,
        [("n", Value::U64(3)), ("by", Value::Str("static"))]
    );
    assert_eq!(mid.args, [("f", Value::F64(0.5)), ("late", Value::I64(-7))]);
    assert!(inner.args.is_empty());
    assert!(s.iter().all(|s| s.cat == "trace"));
    assert_eq!(d.dropped, 0);
}

/// `Span::arg` past the fourth argument is ignored, the first four kept
/// (a macro call with five does not compile: `span!`'s doc test).
#[test]
#[ignore = "t1"]
fn a_fifth_argument_is_ignored() {
    let _lock = test_lock();
    let session = Session::start(8).unwrap();
    Session::name_thread("args");
    session.record(true);
    {
        let mut s = span!("s", a = 1u8, b = 2u8, c = 3u8);
        s.arg("d", 4u8);
        s.arg("e", 5u8);
    }
    session.record(false);
    let d = session.drain();
    let got = &track(&d, "args")[0].args;
    let want = [("a", 1), ("b", 2), ("c", 3), ("d", 4)].map(|(k, v)| (k, Value::U64(v)));
    assert_eq!(got[..], want);
}

/// Two threads, two tracks: one registered by `name_thread` holds its own
/// slices under that name; one that records without it is `thread-N`, its
/// first event a slice `register` that ends before its first slice; the
/// thread that started the session has a track without a `register`.
#[test]
#[ignore = "t1"]
fn two_threads_two_tracks() {
    let _lock = test_lock();
    let session = Session::start(64).unwrap();
    Session::name_thread("starter");
    session.record(true);
    {
        scope!("on_starter");
    }
    std::thread::spawn(|| {
        Session::name_thread("named");
        scope!("on_named");
    })
    .join()
    .unwrap();
    std::thread::spawn(|| {
        scope!("on_unnamed");
    })
    .join()
    .unwrap();
    session.record(false);
    let d = session.drain();
    let names = |t: &str| track(&d, t).iter().map(|s| s.name).collect::<Vec<_>>();
    assert_eq!(names("starter"), ["on_starter"]);
    assert_eq!(names("named"), ["on_named"]);
    let unnamed: Vec<_> = d
        .tracks
        .iter()
        .filter(|t| t.slices.iter().any(|s| s.name == "on_unnamed"))
        .collect();
    assert_eq!(unnamed.len(), 1);
    let t = unnamed[0];
    let n = t.name.strip_prefix("thread-").expect("thread-N");
    assert!(n.parse::<u32>().is_ok(), "{}", t.name);
    assert!(t.thread);
    let [register, slice] = &t.slices[..] else {
        panic!("{:?}", t.slices)
    };
    assert_eq!((register.name, slice.name), ("register", "on_unnamed"));
    assert!(end(register) <= slice.start_ns);
}

/// With no session, and with one whose recording is off: no event, no
/// allocation, and no argument expression of a macro is evaluated.
#[test]
#[ignore = "t1"]
fn not_recording_records_and_allocates_nothing() {
    let _lock = test_lock();
    let evaluated = Cell::new(0u32);
    let sites = || {
        for _ in 0..100 {
            scope!(
                "scope",
                n = {
                    evaluated.set(evaluated.get() + 1);
                    1u32
                }
            );
            let mut s = span!(
                "span",
                n = {
                    evaluated.set(evaluated.get() + 1);
                    1u32
                }
            );
            s.arg("late", 1u32);
            counter("counter", 1);
            track_slice(Track("track"), "slice", 1, 2, &[]);
        }
    };
    assert_eq!(allocations(sites), 0, "no session");
    let session = Session::start(64).unwrap();
    Session::name_thread("off");
    assert_eq!(allocations(sites), 0, "recording never on");
    session.record(true);
    session.record(false);
    assert_eq!(allocations(sites), 0, "recording off again");
    assert_eq!(evaluated.get(), 0);
    assert_eq!(session.drain(), Drained::default());
}

/// Recording on: 10^4 slices, nested in pairs, with arguments, allocate
/// nothing on the measuring thread, are all kept, and take under 1 µs
/// each (a loose bound: a loaded machine must not fail it).
#[test]
#[ignore = "t1"]
fn a_recorded_slice_allocates_nothing() {
    let _lock = test_lock();
    let session = Session::start(10_000).unwrap();
    Session::name_thread("many");
    session.record(true);
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let t = Instant::now();
        let n = allocations(|| {
            for i in 0..5_000u32 {
                scope!("outer", i = i);
                let mut s = span!("inner");
                s.arg("late", i);
            }
        });
        best = best.min(t.elapsed().as_nanos() as f64 / 1e4);
        assert_eq!(n, 0);
        let d = session.drain();
        assert_eq!((track(&d, "many").len(), d.dropped), (10_000, 0));
    }
    session.record(false);
    assert!(best < 1_000.0, "{best} ns a slice");
}

/// A full buffer drops and counts: 8 events a thread, 20 slices: the
/// first 8 drained, 12 dropped; the drain leaves the buffer empty and the
/// count 0; the buffer is each thread's own.
#[test]
#[ignore = "t1"]
fn a_full_buffer_drops_and_counts() {
    let _lock = test_lock();
    let session = Session::start(8).unwrap();
    Session::name_thread("full");
    session.record(true);
    for i in 0..20u32 {
        scope!("s", i = i);
    }
    std::thread::spawn(|| {
        Session::name_thread("other");
        for _ in 0..8 {
            scope!("s");
        }
    })
    .join()
    .unwrap();
    let d = session.drain();
    let kept: Vec<_> = track(&d, "full").iter().map(|s| s.args[0].1).collect();
    assert_eq!(kept, (0..8).map(Value::U64).collect::<Vec<_>>());
    assert_eq!(track(&d, "other").len(), 8);
    assert_eq!(d.dropped, 12);
    assert_eq!(session.drain(), Drained::default());
    {
        scope!("again");
    }
    let d = session.drain();
    assert_eq!((track(&d, "full").len(), d.dropped), (1, 0));
}

/// One session a process: a second `start` is `Busy`, from another thread
/// too, and changes nothing; after the first drops, one starts again,
/// with no event of the last.
#[test]
#[ignore = "t1"]
fn one_session_a_process() {
    let _lock = test_lock();
    let first = Session::start(8).unwrap();
    Session::name_thread("one");
    first.record(true);
    {
        scope!("before");
    }
    assert_eq!(Session::start(8).err(), Some(Busy));
    let other = std::thread::spawn(|| Session::start(8).err());
    assert_eq!(other.join().unwrap(), Some(Busy));
    {
        scope!("after");
    }
    assert_eq!(track(&first.drain(), "one").len(), 2);
    {
        scope!("left");
    }
    drop(first);
    {
        scope!("between");
    }
    let second = Session::start(8).unwrap();
    Session::name_thread("two");
    {
        scope!("not recording yet");
    }
    second.record(true);
    {
        scope!("new");
    }
    let d = second.drain();
    let names: Vec<_> = track(&d, "two").iter().map(|s| s.name).collect();
    assert_eq!(names, ["new"]);
    assert!(d.tracks.iter().all(|t| t.name != "one"));
}

/// The clock never goes back, and a slice's start and end, and a
/// counter's time, lie between two reads of it taken around them.
#[test]
#[ignore = "t1"]
fn times_are_the_clocks() {
    let _lock = test_lock();
    let mut last = clock::now();
    for _ in 0..10_000 {
        let t = clock::now();
        assert!(t >= last);
        last = t;
    }
    let t = Instant::now();
    let c = clock::now();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let (dc, dt) = (clock::now() - c, t.elapsed().as_nanos() as u64);
    assert!((5_000_000..=dt + 1_000).contains(&dc), "{dc} of {dt} ns");

    let session = Session::start(8).unwrap();
    Session::name_thread("clock");
    session.record(true);
    let a = clock::now();
    let span = span!("s");
    let b = clock::now();
    tick();
    let c = clock::now();
    drop(span);
    let e = clock::now();
    counter("n", 5);
    let f = clock::now();
    session.record(false);
    let d = session.drain();
    let s = &track(&d, "clock")[0];
    assert!((a..=b).contains(&s.start_ns));
    assert!((c..=e).contains(&end(s)));
    assert!((e..=f).contains(&d.counters[0].at_ns));
}

/// `track_slice` and `counter` come out of `drain` as given: each track
/// its own, not a thread, its slices in the order given even when they
/// overlap, the times untouched; a fifth argument ignored; the counters
/// in the order recorded.
#[test]
#[ignore = "t1"]
fn tracks_and_counters_come_out_as_given() {
    let _lock = test_lock();
    let session = Session::start(16).unwrap();
    Session::name_thread("given");
    session.record(true);
    let five = ["a", "b", "c", "d", "e"].map(|k| (k, Value::F64(1.5)));
    track_slice(Track("work"), "late", 900, 40, &[("v", Value::U64(9))]);
    track_slice(Track("work"), "early", 100, 850, &five);
    track_slice(Track("more"), "one", 7, 0, &[]);
    counter("held", 12);
    counter("bytes", u64::MAX);
    counter("held", 3);
    session.record(false);
    let d = session.drain();
    let slice = |name, start_ns, dur_ns, args: &[_]| Slice {
        name,
        cat: "",
        start_ns,
        dur_ns,
        args: args.to_vec(),
    };
    assert_eq!(
        track(&d, "work"),
        [
            slice("late", 900, 40, &[("v", Value::U64(9))]),
            slice("early", 100, 850, &five[..4]),
        ]
    );
    assert_eq!(track(&d, "more"), [slice("one", 7, 0, &[])]);
    assert!(d.tracks.iter().all(|t| !t.thread));
    let counters: Vec<_> = d
        .counters
        .iter()
        .map(|&Counter { name, value, .. }| (name, value))
        .collect();
    assert_eq!(counters, [("held", 12), ("bytes", u64::MAX), ("held", 3)]);
}
