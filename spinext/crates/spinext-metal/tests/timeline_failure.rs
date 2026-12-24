// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step g1 of design/030: the model of a failed command buffer
//! (`model/timeline.rs`), on every host, no GPU.
//!
//! - `random_failures`: seeded runs of every operation, with failures
//!   scripted at random and recoveries whose clock finishes the work,
//!   fails it or runs out. After every operation the model's own
//!   invariants ([`Model::check`]) and this file's, which are kept apart
//!   from the model's: what section 2's columns (a) and (b) say of the
//!   operation, and which values are lost.
//! - `recovered_is_new`: a recovered model and a new one given the same
//!   operations do the same.
//! - By hand: a failure met by a compaction's settling, an early flush's
//!   guard, the renders of an open frame, `raster_value`, a wait and a
//!   release; the limit of 2 s; two resets' lost values; the wrappers'
//!   panics; the timeline alone.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use spinext_core::{Error, RasterId};
use spinext_metal::model::timeline::{
    Early, Event, Guarded, Model, PoolRead, RECOVER_LIMIT, RenderKind, Rendered, ScriptedQueue,
    SlotState, Timeline, TimelineValue,
};

const MS: Duration = Duration::from_millis(1);

/// The text of a wait's panic, which every wrapper but `poll` has.
const WAIT_TEXT: &str = "internal error: a render's command buffer did not complete: ";

/// The text of a poll's panic.
const POLL_TEXT: &str =
    "internal error: a flush's or a joined render's command buffer did not complete: ";

fn tv(v: u64) -> TimelineValue {
    TimelineValue::new(v)
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn percent(&mut self, p: u64) -> bool {
        self.below(100) < p
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u64) as usize]
    }
}

/// The panic's text; the call must panic.
fn panic_text(what: &str, call: impl FnOnce()) -> String {
    let payload = match catch_unwind(AssertUnwindSafe(call)) {
        Ok(()) => panic!("{what}: no panic"),
        Err(payload) => payload,
    };
    match payload.downcast::<String>() {
        Ok(text) => *text,
        Err(payload) => (*payload.downcast::<&str>().expect("a panic with a text")).to_owned(),
    }
}

fn checked(what: &str, m: &Model) {
    if let Err(v) = m.check() {
        panic!("{what}: invariant {}: {}", v.invariant, v.what);
    }
}

// ---- Random runs ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Queue(u64),
    Render(Kind, bool, bool),
    Early,
    Flush(bool),
    RasterValue(RasterId),
    Release(RasterId),
    WaitUntil(u64),
    Poll,
    WaitAll,
    Begin,
    Abandon,
    Finish(u64),
    Fail(u64),
    Recover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Image,
    InPlace,
    Waited,
}

impl Kind {
    fn of(self) -> RenderKind {
        match self {
            Self::Image => RenderKind::Image,
            Self::InPlace => RenderKind::InPlace,
            Self::Waited => RenderKind::Waited,
        }
    }
}

/// What the model shows of itself before an operation.
#[derive(Debug, PartialEq)]
struct Before {
    failure: Option<(Option<TimelineValue>, String)>,
    completed: u64,
    issued: u64,
    waits: u64,
    blocking: u64,
    compactions: u32,
    queued: usize,
    frame_open: bool,
    compact_pending: bool,
}

fn before(m: &Model) -> Before {
    Before {
        failure: m.failure().map(|f| (f.value, f.error.clone())),
        completed: m.completed().get(),
        issued: m.issued().get(),
        waits: m.timeline().waits(),
        blocking: m.timeline().blocking_waits(),
        compactions: m.compactions(),
        queued: m.queued_fills(),
        frame_open: m.frame_open(),
        compact_pending: m.compact_pending(),
    }
}

/// Where the failures of a set of runs were met, to show that they met
/// what the cases are for.
#[derive(Debug, Default)]
struct Seen {
    /// Failures first seen, by the operation that met them.
    met: BTreeMap<&'static str, u64>,
    /// Of those, by a wait: the failed one was behind a running one.
    met_by_wait: u64,
    /// Of those, in an open frame.
    met_in_frame: u64,
    /// Of those, with a compaction due.
    met_compaction_due: u64,
    /// Operations refused because a failure was latched.
    refused: u64,
    /// Recoveries that waited for work, that ran out of time, and that
    /// were a run's second or later.
    recovered_after_waiting: u64,
    timed_out: u64,
    recovered_again: u64,
}

fn name(op: Op) -> &'static str {
    match op {
        Op::Queue(_) => "queue",
        Op::Render(..) => "render",
        Op::Early => "early",
        Op::Flush(_) => "flush",
        Op::RasterValue(_) => "raster_value",
        Op::Release(_) => "release",
        Op::WaitUntil(_) => "wait_until",
        Op::Poll => "poll",
        Op::WaitAll => "wait_all",
        Op::Begin | Op::Abandon => "frame",
        Op::Finish(_) | Op::Fail(_) => "completion",
        Op::Recover => "recover",
    }
}

/// The run's own record.
#[derive(Default)]
struct Shadow {
    held: Vec<RasterId>,
    ids: u32,
    /// The values scripted to fail, with their texts.
    failing: BTreeMap<u64, String>,
    /// The lost values of the recoveries made: above the first, up to the
    /// second.
    lost: Vec<(u64, u64)>,
}

impl Shadow {
    /// The first scripted failure not in a recovery's past.
    fn next_failure(&self) -> Option<(u64, &str)> {
        let past = self.lost.last().map_or(0, |&(_, issued)| issued);
        self.failing
            .range(past + 1..)
            .next()
            .map(|(&v, e)| (v, e.as_str()))
    }
}

fn pick_op(rng: &mut Rng, m: &Model, sh: &Shadow) -> Op {
    let unfinished = m.unfinished();
    let kinds = [Kind::Image, Kind::InPlace, Kind::InPlace, Kind::Waited];
    if m.failure().is_some() && rng.percent(20) {
        return Op::Recover;
    }
    match rng.below(100) {
        0..20 => Op::Queue(1 + rng.below(40)),
        20..36 => Op::Render(rng.pick(&kinds), rng.percent(85), rng.percent(20)),
        36..44 if m.queued_fills() > 0 => Op::Early,
        44..48 => Op::Flush(rng.percent(20)),
        48..52 if !sh.held.is_empty() => Op::RasterValue(rng.pick(&sh.held)),
        52..68 if !sh.held.is_empty() => Op::Release(rng.pick(&sh.held)),
        68..71 => Op::WaitUntil(rng.below(m.issued().get() + 1)),
        71..73 => Op::Poll,
        73..74 => Op::WaitAll,
        74..78 => Op::Begin,
        78..79 => Op::Abandon,
        79..80 => Op::Recover,
        80..84 if !unfinished.is_empty() => Op::Fail(rng.pick(&unfinished).get()),
        84..100 if !unfinished.is_empty() => {
            // Mostly the oldest, so that completed advances; else any.
            let at = if rng.percent(60) {
                0
            } else {
                rng.below(unfinished.len() as u64) as usize
            };
            Op::Finish(unfinished[at].get())
        }
        _ => Op::Queue(1 + rng.below(40)),
    }
}

/// The events a poll, a wait or an access leaves.
fn touched(events: &[Event]) -> bool {
    !events
        .iter()
        .all(|e| matches!(e, Event::Release { .. } | Event::Fold { .. }))
}

fn recover(rng: &mut Rng, m: &mut Model, sh: &mut Shadow, seen: &mut Seen, what: &str) {
    let b = before(m);
    let slots = format!("{:?}", m.slots());
    // The clock: steps of up to `step` ms; at each, each running command
    // buffer ends with a chance of `chance` in 100, in error one time in
    // four.
    let step = rng.pick(&[1, 40, 700, 1999, 2000]);
    let chance = rng.pick(&[0, 2, 30, 100]);
    let mut at = Duration::ZERO;
    let mut calls = 0;
    let done = m.recover(|q| {
        assert!(
            at < RECOVER_LIMIT,
            "{what}: the clock asked again at {at:?}"
        );
        assert!(
            !q.unfinished().is_empty(),
            "{what}: the clock asked with nothing running"
        );
        calls += 1;
        at += MS * (1 + rng.below(step) as u32);
        for place in q.unfinished() {
            if rng.percent(chance) {
                let ended = if rng.percent(25) {
                    q.fail(place, "ended during the recovery")
                } else {
                    q.finish(place)
                };
                ended.expect("a running command buffer");
            }
        }
        at
    });
    if b.failure.is_none() {
        assert_eq!(done, Ok(()), "{what}: nothing to recover from");
        assert_eq!(calls, 0, "{what}: waited with nothing failed");
        assert_eq!(before(m), b, "{what}: changed with nothing failed");
        return;
    }
    let after = before(m);
    if m.unfinished().is_empty() {
        assert_eq!(done, Ok(()), "{what}: all finished at {at:?}");
        seen.recovered_after_waiting += u64::from(calls > 0);
        seen.recovered_again += u64::from(!sh.lost.is_empty());
        if b.completed < b.issued {
            sh.lost.push((b.completed, b.issued));
        }
        assert_eq!(after.failure, None, "{what}");
        assert_eq!(
            (after.completed, after.issued),
            (b.issued, b.issued),
            "{what}: completed and issued"
        );
        assert_eq!((after.waits, after.blocking), (b.waits, b.blocking));
        assert_eq!((after.queued, after.frame_open), (0, false), "{what}");
        assert!(!after.compact_pending, "{what}: a compaction due");
        assert!(m.pending().is_empty(), "{what}: a release pending");
        assert_eq!((m.live(), m.holes()), (0, 0), "{what}: live and holes");
        for &raster in &sh.held {
            let unknown = Error::UnknownRaster {
                raster,
                instance: None,
            };
            assert_eq!(m.ready_at(raster), Err(unknown), "{what}: ready_at");
            assert_eq!(m.raster_value(raster), Err(unknown), "{what}: value");
            assert_eq!(m.release(raster), Err(unknown), "{what}: release");
        }
        assert_eq!(m.issued().get(), b.issued, "{what}: an old id committed");
        sh.held.clear();
    } else {
        assert_eq!(done, Err(Error::GpuFailed), "{what}: work still runs");
        assert!(at >= RECOVER_LIMIT, "{what}: gave up at {at:?}");
        seen.timed_out += 1;
        assert_eq!(after, b, "{what}: changed by a recovery that failed");
        assert_eq!(format!("{:?}", m.slots()), slots, "{what}: the slots");
    }
}

/// Runs `op`: whether it failed. Recoveries apart.
fn apply(m: &mut Model, sh: &mut Shadow, op: Op, what: &str) -> Option<bool> {
    fn failed<T>(r: Result<T, Error>, what: &str) -> Option<bool> {
        match r {
            Ok(_) => Some(false),
            Err(Error::GpuFailed) => Some(true),
            Err(e) => panic!("{what}: {e}"),
        }
    }
    match op {
        Op::Queue(size) => {
            let queued = m.try_queue(size);
            if let Ok(id) = queued {
                assert_eq!(id.0, sh.ids, "{what}: the id");
                sh.ids += 1;
                sh.held.push(id);
            }
            failed(queued, what)
        }
        Op::Render(kind, damaged, grow) => failed(m.try_render_as(kind.of(), damaged, grow), what),
        Op::Early => failed(m.try_early_flush(), what),
        Op::Flush(grow) => failed(m.try_flush(grow), what),
        Op::RasterValue(id) => failed(m.raster_value(id), what),
        Op::Release(id) => {
            assert_eq!(m.release(id), Ok(()), "{what}: a held raster");
            sh.held.retain(|&h| h != id);
            None
        }
        Op::WaitUntil(v) => failed(m.try_wait_until(tv(v)), what),
        Op::Poll => failed(m.try_poll(), what),
        Op::WaitAll => failed(m.try_wait_all(), what),
        Op::Begin => {
            m.begin_frame();
            None
        }
        Op::Abandon => {
            m.abandon_frame();
            None
        }
        Op::Finish(v) => {
            m.finish(tv(v)).expect("a running command buffer");
            None
        }
        Op::Fail(v) => {
            let text = format!("scripted {v}");
            m.fail(tv(v), &text).expect("a running command buffer");
            sh.failing.insert(v, text);
            None
        }
        Op::Recover => unreachable!("run apart"),
    }
}

fn run(seed: u64, seen: &mut Seen) {
    let mut rng = Rng(seed);
    let mut m = Model::new();
    let mut sh = Shadow::default();
    for step in 0..200 {
        let op = pick_op(&mut rng, &m, &sh);
        let what = format!("seed {seed}, step {step}, {op:?}");
        if op == Op::Recover {
            recover(&mut rng, &mut m, &mut sh, seen, &what);
        } else {
            step_op(&mut m, &mut sh, op, seen, &what);
        }
        checked(&what, &m);

        // Which values are lost, for good.
        let (completed, issued) = (m.completed().get(), m.issued().get());
        for v in 0..=issued + 2 {
            let now = m.failure().is_some() && v > completed && v <= issued;
            let earlier = sh.lost.iter().any(|&(c, i)| v > c && v <= i);
            assert_eq!(m.is_lost(tv(v)), now || earlier, "{what}: value {v} lost");
        }
        if let Some(&id) = sh.held.last() {
            let ready = m.ready_at(id);
            match m.failure() {
                Some(_) => assert_eq!(ready, Err(Error::GpuFailed), "{what}: ready_at"),
                None => assert!(ready.is_ok(), "{what}: ready_at {ready:?}"),
            }
        }
    }
}

/// One operation that is not a recovery, with what section 2 says of it.
fn step_op(m: &mut Model, sh: &mut Shadow, op: Op, seen: &mut Seen, what: &str) {
    let b = before(m);
    // The failure the first poll of the operation reaches, if any: every
    // command buffer up to it has finished.
    let reachable = sh
        .next_failure()
        .is_some_and(|(f, _)| (b.completed + 1..=f).all(|v| m.timeline().source().is_finished(v)));
    let failed = apply(m, sh, op, what);
    let after = before(m);
    let polls = !matches!(
        op,
        Op::Queue(_) | Op::Begin | Op::Abandon | Op::Finish(_) | Op::Fail(_) | Op::WaitAll
    );

    if b.failure.is_some() {
        // Column (a).
        assert_ne!(failed, Some(false), "{what}: Ok while failed");
        seen.refused += u64::from(failed == Some(true));
        assert!(!touched(m.events()), "{what}: {:?}", m.events());
        assert_eq!(after.failure, b.failure, "{what}: the failure");
        assert_eq!(
            (after.completed, after.issued, after.waits, after.blocking),
            (b.completed, b.issued, b.waits, b.blocking),
            "{what}: completed, issued and the waits, while failed"
        );
        if !matches!(op, Op::Release(_)) {
            assert_eq!(after.queued, b.queued, "{what}: the queue");
        }
        return;
    }
    let Some((value, error)) = after.failure else {
        // No failure seen: none was there to be seen.
        assert_ne!(failed, Some(true), "{what}: failed with nothing latched");
        if polls {
            assert!(!reachable, "{what}: a poll passed a failure");
            if let Some((f, _)) = sh.next_failure() {
                assert_ne!(f, after.completed + 1, "{what}: the oldest in flight");
            }
        }
        if let Some((f, _)) = sh.next_failure() {
            assert!(after.completed < f, "{what}: completed passed value {f}");
        }
        return;
    };
    // Column (b).
    *seen.met.entry(name(op)).or_default() += 1;
    seen.met_by_wait += u64::from(!reachable);
    seen.met_in_frame += u64::from(b.frame_open);
    seen.met_compaction_due += u64::from(b.compact_pending && !reachable);
    assert_ne!(failed, Some(false), "{what}: Ok, having seen the failure");
    let (f, text) = sh.next_failure().expect("a failure was scripted");
    assert_eq!((value, error.as_str()), (Some(tv(f)), text), "{what}");
    assert_eq!(after.completed, f - 1, "{what}: completed");
    if let Op::Release(_) = op {
        assert_eq!(
            (after.waits, after.issued),
            (b.waits, b.issued),
            "{what}: a release waited or committed"
        );
    }
    if reachable {
        assert_eq!(after.issued, b.issued, "{what}: committed after a failure");
        assert!(!touched(m.events()), "{what}: {:?}", m.events());
    }
}

/// Section 2's columns (a) and (b) on every operation, F1 to F4 and I1 to
/// I8 after each, and which values are lost, over runs of 200 operations.
///
/// Mutations: `completed` past the failed value; `release` failing;
/// `check` left out of an operation; a compaction encoded after a failed
/// settling; `reset` not recording the lost values; a recovery that keeps
/// the queue, the open frame or a raster; the limit ignored.
#[test]
fn random_failures() {
    let mut seen = Seen::default();
    for seed in 0..800 {
        run(seed, &mut seen);
    }
    println!("{seen:?}");
    for op in [
        "render",
        "early",
        "flush",
        "raster_value",
        "release",
        "wait_until",
        "poll",
        "wait_all",
    ] {
        let met = seen.met.get(op).copied().unwrap_or(0);
        assert!(met >= 3, "{op} met {met} failures: {seen:?}");
    }
    for (what, count) in [
        ("met by a wait", seen.met_by_wait),
        ("met in an open frame", seen.met_in_frame),
        ("met by a wait, a compaction due", seen.met_compaction_due),
        ("operations refused", seen.refused),
        ("recoveries that waited", seen.recovered_after_waiting),
        ("recoveries out of time", seen.timed_out),
        ("second recoveries", seen.recovered_again),
    ] {
        assert!(count >= 10, "{what}: {count}: {seen:?}");
    }
}

// ---- A recovered model is a new one ----

/// What an observer sees of `m`, values counted from `base`.
fn observed(m: &Model, base: &Before) -> String {
    let rel = |v: TimelineValue| v.get().saturating_sub(base.issued);
    let slots: Vec<String> = m
        .slots()
        .iter()
        .map(|s| match *s {
            SlotState::Queued { size } => format!("queued {size}"),
            SlotState::Held {
                size,
                ready_at,
                learned,
            } => format!("held {size} at {} {learned}", rel(ready_at)),
            SlotState::Pending {
                size,
                ready_at,
                learned,
            } => format!("pending {size} at {} {learned}", rel(ready_at)),
            SlotState::Free => "free".to_owned(),
        })
        .collect();
    format!(
        "{slots:?} free {:?} live {} holes {} due {} compactions {} blocked {} completed {} \
         issued {} open {}",
        m.free_list(),
        m.live(),
        m.holes(),
        m.compact_pending(),
        m.compactions() - base.compactions,
        m.timeline().blocking_waits() - base.blocking,
        rel(m.completed()),
        rel(m.issued()),
        m.frame_open(),
    )
}

/// Section 2, column (c): after a recovery the calls do as on a new
/// renderer. A model is brought to a random state, failed and recovered;
/// then it and a new one take the same operations.
///
/// Mutations: a recovery that keeps the early flushes' group, the holes,
/// a due compaction, a pending release or a free slot.
#[test]
fn recovered_is_new() {
    let mut compared = 0;
    for seed in 0..400u64 {
        let mut rng = Rng(seed ^ 0x030);
        let mut old = Model::new();
        let mut sh = Shadow::default();
        let mut seen = Seen::default();
        while old.failure().is_none() {
            let op = pick_op(&mut rng, &old, &sh);
            if op != Op::Recover {
                step_op(&mut old, &mut sh, op, &mut seen, &format!("seed {seed}"));
            }
        }
        // Operations while failed leave nothing behind either.
        for _ in 0..rng.below(6) {
            let op = pick_op(&mut rng, &old, &sh);
            if op != Op::Recover {
                step_op(&mut old, &mut sh, op, &mut seen, &format!("seed {seed}"));
            }
        }
        for v in old.unfinished() {
            old.finish(v).expect("a running command buffer");
        }
        old.recover(|_| panic!("seed {seed}: nothing runs"))
            .expect("a recovery with nothing running");

        let mut new = Model::new();
        let (b_old, b_new) = (before(&old), before(&new));
        let first = sh.ids;
        let mut held: Vec<u32> = Vec::new();
        let mut count = 0;
        for step in 0..60 {
            let what = format!("seed {seed}, step {step} after the recovery");
            let relative = |r: Rendered, base: &Before| -> (Option<u64>, Vec<u64>) {
                let of = |v: TimelineValue| v.get() - base.issued;
                (r.value.map(of), r.earlier.into_iter().map(of).collect())
            };
            let early = |e: Early, base: &Before| match e {
                Early::Made(v) => Some(v.get() - base.issued),
                Early::Deferred => None,
            };
            match rng.below(100) {
                0..35 => {
                    let size = 1 + rng.below(40);
                    let (a, b) = (old.queue(size), new.queue(size));
                    assert_eq!((a.0 - first, b.0), (count, count), "{what}: ids");
                    held.push(count);
                    count += 1;
                }
                35..55 => {
                    let kind = rng.pick(&[Kind::Image, Kind::InPlace, Kind::Waited]);
                    let (damaged, grow) = (rng.percent(85), rng.percent(20));
                    let a = relative(old.render_as(kind.of(), damaged, grow), &b_old);
                    let b = relative(new.render_as(kind.of(), damaged, grow), &b_new);
                    assert_eq!(a, b, "{what}: {kind:?}");
                }
                55..65 if new.queued_fills() > 0 => {
                    let (a, b) = (old.early_flush(), new.early_flush());
                    assert_eq!(early(a, &b_old), early(b, &b_new), "{what}: early");
                }
                65..80 if !held.is_empty() => {
                    let at = rng.below(held.len() as u64) as usize;
                    let id = held.swap_remove(at);
                    old.release(RasterId(first + id)).expect("a held raster");
                    new.release(RasterId(id)).expect("a held raster");
                }
                80..84 => {
                    old.begin_frame();
                    new.begin_frame();
                }
                84..88 => {
                    let (a, b) = (old.flush(false), new.flush(false));
                    assert_eq!(
                        a.map(|v| v.get() - b_old.issued),
                        b.map(TimelineValue::get),
                        "{what}: flush"
                    );
                }
                _ => {
                    if let Some(v) = new.unfinished().first() {
                        new.finish(*v).expect("a running command buffer");
                        old.finish(tv(v.get() + b_old.issued))
                            .expect("a running command buffer");
                    }
                }
            }
            assert_eq!(observed(&old, &b_old), observed(&new, &b_new), "{what}");
            checked(&what, &old);
            compared += 1;
        }
    }
    assert_eq!(compared, 400 * 60);
}

// ---- By hand ----

/// Asserts that `m` latched value `v` with `text` and nothing past it.
fn assert_latched(what: &str, m: &Model, v: u64, text: &str) {
    let f = m
        .failure()
        .unwrap_or_else(|| panic!("{what}: nothing latched"));
    assert_eq!(f.value, Some(tv(v)), "{what}: the value");
    assert_eq!(f.error, text, "{what}: the text");
    assert_eq!(m.completed(), tv(v - 1), "{what}: completed");
    checked(what, m);
}

/// A model with a compaction due and the value it must settle, 3, failed
/// behind a running value 2: raster 0 of 10 written by value 1, learned
/// and released; rasters 1 (value 2, an early flush) and 2 (value 3, a
/// render) unlearned; raster 3 queued.
fn compaction_due() -> Model {
    let mut m = Model::new();
    let a = m.queue(10);
    m.flush(false);
    m.queue(5);
    assert_eq!(m.early_flush(), Early::Made(tv(2)));
    m.queue(5);
    assert_eq!(m.render(true, false), tv(3));
    m.release(a).expect("a held raster");
    assert!(m.compact_pending(), "no compaction due");
    m.queue(3);
    m.fail(tv(3), "the settled one").expect("value 3 runs");
    checked("a compaction due", &m);
    m
}

/// The settling before a compaction meets the failure, in each call that
/// can start one: nothing is compacted, the table is not written, nothing
/// is committed, and the fill stays queued.
///
/// Mutation: the compaction encoded, or the table written, though the
/// settling's wait failed.
#[test]
fn a_compaction_settling() {
    type Call = fn(&mut Model) -> Result<(), Error>;
    let calls: [(&str, Call); 3] = [
        ("flush", |m| m.try_flush(false).map(drop)),
        ("raster_value", |m| m.raster_value(RasterId(3)).map(drop)),
        ("render", |m| {
            m.try_render_as(RenderKind::InPlace, true, false).map(drop)
        }),
    ];
    for (what, call) in calls {
        let mut m = compaction_due();
        let b = before(&m);
        assert_eq!(call(&mut m), Err(Error::GpuFailed), "{what}");
        assert_latched(what, &m, 3, "the settled one");
        assert_eq!(m.compactions(), 0, "{what}: compacted");
        assert_eq!(m.issued(), tv(3), "{what}: committed");
        assert_eq!(m.queued_fills(), 1, "{what}: the queue");
        assert_eq!(m.timeline().blocking_waits(), b.blocking + 1, "{what}");
        for e in m.events() {
            let wrote = matches!(
                e,
                Event::Compaction { .. }
                    | Event::Write {
                        what: Guarded::Table | Guarded::Staging(_),
                        ..
                    }
            );
            assert!(!wrote, "{what}: {e:?}");
        }
        assert_eq!(m.target_ready_at(), tv(3), "{what}: the target's writer");
    }
}

/// The early flush's guard never waits, so a failure behind a running
/// command buffer is not seen by it; once the way is free it is, and it
/// is returned, not answered with a deferral.
#[test]
fn an_early_flush() {
    let mut m = compaction_due();
    assert_eq!(m.try_early_flush(), Ok(Early::Deferred));
    assert_eq!(m.failure(), None);
    m.finish(tv(2)).expect("value 2 runs");
    let waits = m.timeline().waits();
    assert_eq!(m.try_early_flush(), Err(Error::GpuFailed));
    assert_latched("the guard", &m, 3, "the settled one");
    assert_eq!(m.timeline().waits(), waits, "the guard waited");
    assert_eq!(m.queued_fills(), 1, "the fill flushed");
    assert_eq!(m.early_records().len(), 1);
}

/// After a recovery the next early flush is a group's first, whichever
/// group was open and whether or not it had deferred.
#[test]
fn an_early_flush_after_a_recovery() {
    for defer in [false, true] {
        let mut m = Model::new();
        for v in 1..=2 {
            m.queue(4);
            assert_eq!(m.early_flush(), Early::Made(tv(v)));
        }
        m.queue(4);
        if defer {
            m.hold_early_set(2, true);
            assert_eq!(m.early_flush(), Early::Deferred);
            m.hold_early_set(2, false);
        }
        m.fail(tv(1), "an early one").expect("value 1 runs");
        assert_eq!(m.try_early_flush(), Err(Error::GpuFailed));
        assert_latched("early", &m, 1, "an early one");
        m.finish(tv(2)).expect("value 2 runs");
        m.recover(|_| panic!("nothing runs")).expect("recovers");
        assert_eq!(m.queued_fills(), 0);
        m.queue(4);
        assert_eq!(m.early_flush(), Early::Made(tv(3)), "deferred: {defer}");
        assert_eq!(m.early_records().last().expect("made").k, 0);
        checked("early flushes after a recovery", &m);
    }
}

/// A failure met by the second render of an open frame: the frame stays
/// as it is, `begin_frame` and `abandon_frame` neither wait nor report,
/// the next render reports, and the recovery closes the frame.
///
/// Mutation: a recovery that leaves the frame open, whose next render
/// then takes the old slot's next set.
#[test]
fn an_open_frame() {
    let mut m = Model::new();
    m.begin_frame();
    m.queue(4);
    let image = |m: &mut Model| m.try_render_as(RenderKind::Image, true, false);
    assert_eq!(image(&mut m).expect("renders").value, Some(tv(1)));
    assert_eq!(image(&mut m).expect("renders").value, Some(tv(2)));
    m.fail(tv(1), "an image's").expect("value 1 runs");
    assert!(m.failure().is_none(), "seen without a poll");
    assert_eq!(image(&mut m), Err(Error::GpuFailed));
    assert_latched("the third render", &m, 1, "an image's");
    assert!(m.frame_open(), "closed by a failure");
    assert_eq!(m.issued(), tv(2));

    let b = before(&m);
    m.abandon_frame();
    m.begin_frame();
    assert_eq!(before(&m), b, "a frame's calls while failed");
    let closing = m.try_render_as(RenderKind::InPlace, true, false);
    assert_eq!(closing, Err(Error::GpuFailed));

    m.finish(tv(2)).expect("value 2 runs");
    m.recover(|_| panic!("nothing runs")).expect("recovers");
    assert!(!m.frame_open(), "open after a recovery");
    m.begin_frame();
    m.queue(4);
    let writes = m.set_writes().len();
    assert_eq!(image(&mut m).expect("renders").value, Some(tv(3)));
    let write = m.set_writes()[writes];
    assert_eq!(write.set, 0, "a new frame's first set");
    checked("a frame after a recovery", &m);
}

/// After a recovery the new pool's state is known, though the last flush
/// before it was not learned: it is not read until a flush has written it.
///
/// Mutation: a recovery that leaves the state unlearned.
#[test]
fn the_state_after_a_recovery() {
    let reads = |m: &Model| {
        let is_state = |e: &&Event| {
            matches!(
                e,
                Event::Read {
                    what: PoolRead::State,
                    ..
                }
            )
        };
        m.events().iter().filter(is_state).count()
    };
    let mut m = Model::new();
    m.queue(4);
    m.render(true, false);
    m.fail(tv(1), "never learned").expect("value 1 runs");
    assert_eq!(m.try_poll(), Err(Error::GpuFailed));
    m.recover(|_| panic!("nothing runs")).expect("recovers");

    let a = m.queue(4);
    let b = m.queue(4);
    m.release(b).expect("a queued raster");
    assert_eq!(reads(&m), 0, "read with nothing written");
    m.flush(false);
    m.release(a).expect("a held raster");
    assert_eq!(reads(&m), 1, "not read once written");
    checked("the state after a recovery", &m);
}

/// A release is the first to see the failure: `Ok`, no wait, the raster
/// pending, nothing learned, though the command buffer before the failed
/// one, whose raster could be learned, was seen finished by that poll.
///
/// Mutation: `release` passing the poll's failure up.
#[test]
fn a_release_meets_it() {
    let mut m = Model::new();
    let a = m.queue(4);
    m.render(true, false);
    let b = m.queue(6);
    m.render(true, false);
    let c = m.queue(8);
    m.finish(tv(1)).expect("value 1 runs");
    m.fail(tv(2), "met by a release").expect("value 2 runs");
    let waits = m.timeline().waits();
    assert_eq!(m.release(b), Ok(()));
    assert_latched("release", &m, 2, "met by a release");
    assert_eq!(m.timeline().waits(), waits);
    assert_eq!(m.pending().len(), 1);
    // And while failed: a held one, and a queued one, which leaves the
    // queue.
    assert_eq!(m.release(a), Ok(()));
    assert_eq!(m.release(c), Ok(()));
    assert_eq!((m.queued_fills(), m.pending().len()), (0, 2));
    assert_eq!((m.live(), m.holes()), (0, 0), "learned after a failure");
    for id in [a, b, c] {
        let unknown = Error::UnknownRaster {
            raster: id,
            instance: None,
        };
        assert_eq!(m.release(id), Err(unknown), "released twice");
    }
    checked("releases while failed", &m);
}

/// A wait for a value below the failed one completes it and fails, having
/// seen the other; the lower value is not lost.
#[test]
fn a_wait_below_the_failure() {
    let mut m = Model::new();
    let a = m.queue(4);
    m.render(true, false);
    m.queue(4);
    m.render(true, false);
    m.fail(tv(2), "the next one").expect("value 2 runs");
    assert_eq!(m.raster_value(a), Err(Error::GpuFailed));
    assert_latched("raster_value", &m, 2, "the next one");
    assert!(
        !m.events().iter().any(|e| matches!(e, Event::Read { .. })),
        "read after the failure: {:?}",
        m.events()
    );
    assert!(!m.is_lost(tv(1)) && m.is_lost(tv(2)));
    let waits = m.timeline().waits();
    assert_eq!(m.try_wait_until(tv(1)), Err(Error::GpuFailed));
    assert_eq!(m.timeline().waits(), waits, "a wait counted while failed");
}

/// The limit: with work that never ends the recovery gives up at 2 s,
/// changed nothing, and can be called again; work that ends just before
/// the limit is waited for.
///
/// Mutations: no limit (the clock's assertion); a limit of 1 s; a state
/// changed before the limit is reached.
#[test]
fn the_limit() {
    assert_eq!(RECOVER_LIMIT, Duration::from_secs(2));
    let mut m = Model::new();
    let a = m.queue(4);
    m.render(true, false);
    m.queue(4);
    m.render(true, false);
    m.fail(tv(1), "stopped").expect("value 1 runs");
    assert_eq!(m.try_poll(), Err(Error::GpuFailed));
    let b = before(&m);

    let mut calls = 0u32;
    let gave_up = m.recover(|_| {
        calls += 1;
        assert!(calls <= 2_001, "no limit");
        MS * calls
    });
    assert_eq!(gave_up, Err(Error::GpuFailed));
    assert!((1_999..=2_001).contains(&calls), "gave up after {calls} ms");
    assert_eq!(before(&m), b, "changed at the limit");
    assert!(m.resets().is_empty());
    assert!(m.release(a).is_ok(), "the raster was released");
    checked("the limit", &m);

    let mut calls = 0u32;
    m.recover(|q| {
        calls += 1;
        if calls == 1_999 {
            q.finish(2).expect("value 2 runs");
        }
        MS * calls
    })
    .expect("the work ended before the limit");
    assert_eq!(calls, 1_999, "waited on after the end");
    assert_eq!((m.completed(), m.failure()), (tv(2), None));
    checked("a second recovery", &m);
}

/// The lost values of two recoveries, with completed ones between.
///
/// Mutation: only the last reset's values kept.
#[test]
fn two_resets() {
    let mut m = Model::new();
    let fail_at = |m: &mut Model, renders: u64, done: u64| {
        let from = m.issued().get();
        for _ in 0..renders {
            m.queue(4);
            m.render_as(RenderKind::InPlace, true, false);
        }
        for v in from + 1..=from + done {
            m.finish(tv(v)).expect("it runs");
        }
        m.fail(tv(from + done + 1), "again").expect("it runs");
        assert_eq!(m.try_poll(), Err(Error::GpuFailed));
        m.recover(|q| {
            for p in q.unfinished() {
                q.finish(p).expect("it runs");
            }
            MS
        })
        .expect("recovers");
        checked("two resets", m);
    };
    fail_at(&mut m, 2, 1);
    fail_at(&mut m, 2, 0);
    m.queue(4);
    m.render(true, false);
    m.finish(tv(5)).expect("value 5 runs");
    assert_eq!(m.poll(), tv(5));
    let lost: Vec<u64> = (0..=6).filter(|&v| m.is_lost(tv(v))).collect();
    assert_eq!(lost, [2, 3, 4]);
    // A lost value counts as reached, and only that.
    assert!(!m.wait_until(tv(3)), "a wait for a lost value blocked");
}

/// Each wrapper panics with its text and the error's, when it is the
/// first to see the failure and when it is latched already.
///
/// Mutation: a wrapper that returns, or whose text lost the error's.
#[test]
fn wrappers_panic() {
    type Call = fn(&mut Model);
    let calls: [(&str, Call, &str); 8] = [
        ("poll", |m| _ = m.poll(), POLL_TEXT),
        ("wait_until", |m| _ = m.wait_until(tv(1)), WAIT_TEXT),
        ("render", |m| _ = m.render(true, false), WAIT_TEXT),
        ("render, waited", |m| _ = m.render(false, false), WAIT_TEXT),
        (
            "render_as",
            |m| _ = m.render_as(RenderKind::Image, false, false),
            WAIT_TEXT,
        ),
        ("flush", |m| _ = m.flush(false), WAIT_TEXT),
        ("early_flush", |m| _ = m.early_flush(), WAIT_TEXT),
        ("wait_all", |m| m.wait_all(), WAIT_TEXT),
    ];
    let mut unseen = Model::new();
    unseen.queue(4);
    unseen.render(true, false);
    unseen.queue(4);
    unseen.fail(tv(1), "error 7").expect("value 1 runs");
    let mut latched = unseen.clone();
    assert_eq!(latched.try_poll(), Err(Error::GpuFailed));
    for (state, m) in [("unseen", &unseen), ("latched", &latched)] {
        for (what, call, text) in &calls {
            let mut m = m.clone();
            let what = format!("{what}, {state}");
            let got = panic_text(&what, || call(&mut m));
            assert_eq!(got, format!("{text}error 7"), "{what}");
            assert_latched(&what, &m, 1, "error 7");
        }
    }
    // `queue` never polls: it panics once the failure is latched.
    let mut m = unseen.clone();
    m.queue(4);
    assert_eq!(m.failure(), None);
    let mut m = latched;
    let got = panic_text("queue", || _ = m.queue(4));
    assert_eq!(got, format!("{WAIT_TEXT}error 7"));
}

/// The timeline alone: a command buffer without a value latches with
/// `None` and loses everything above completed, what is committed later
/// too; the first failure stays; a reset refuses while work runs.
///
/// Mutations: a later failure replacing the first; `reset` without the
/// look at the statuses.
#[test]
fn the_timeline_alone() {
    let mut t = Timeline::new(ScriptedQueue::new());
    let commit = |t: &mut Timeline<ScriptedQueue>| {
        let ticket = t.source_mut().ticket();
        t.commit(ticket)
    };
    assert_eq!((commit(&mut t), commit(&mut t)), (tv(1), tv(2)));
    t.source_mut().finish(1).expect("value 1 runs");
    assert_eq!(t.try_poll(), Ok(tv(1)));
    assert_eq!(t.latch(None, "an inner one".to_owned()), Error::GpuFailed);
    let first = t.failure().expect("latched").clone();
    assert_eq!((first.value, first.error.as_str()), (None, "an inner one"));
    assert_eq!(commit(&mut t), tv(3));
    t.source_mut().fail(2, "a later one").expect("value 2 runs");
    let _ = t.latch(Some(tv(2)), "a later one".to_owned());
    assert_eq!(t.failure(), Some(&first), "replaced");
    assert_eq!(t.check(), Err(Error::GpuFailed));
    assert_eq!(t.try_poll(), Err(Error::GpuFailed));
    assert_eq!(t.try_wait_until(tv(1)), Err(Error::GpuFailed));
    // A known failure comes before a value never issued.
    assert_eq!(t.try_wait_until(tv(99)), Err(Error::GpuFailed));
    assert_eq!((t.waits(), t.source().waited().len()), (0, 0));
    let lost = |t: &Timeline<ScriptedQueue>| -> Vec<u64> {
        (0..=4).filter(|&v| t.is_lost(tv(v))).collect()
    };
    assert_eq!(lost(&t), [2, 3], "a value committed while failed");

    assert_eq!(t.reset(), Err(Error::GpuFailed), "reset while value 3 runs");
    assert_eq!((t.completed(), t.failure()), (tv(1), Some(&first)));
    assert_eq!(t.in_flight().collect::<Vec<_>>(), [tv(2), tv(3)]);
    let mut asked = 0;
    let waited = t.wait_finished(MS * 5, |q| {
        asked += 1;
        q.finish(3).expect("value 3 runs");
        MS
    });
    assert_eq!((waited, asked, t.waits()), (Ok(()), 1, 0));
    assert_eq!(t.reset(), Ok(()));
    assert_eq!((t.completed(), t.issued()), (tv(3), tv(3)));
    assert_eq!((t.in_flight().count(), t.failure()), (0, None));
    assert_eq!(lost(&t), [2, 3], "lost for good");
    assert_eq!(t.reset(), Ok(()), "with nothing latched");
    assert_eq!(lost(&t), [2, 3]);
    assert_eq!(commit(&mut t), tv(4));
    assert!(!t.is_lost(tv(4)));
}

/// The text a panicking call takes from a failure, by whether a poll or a
/// wait met it; and for work lost before a reset, whichever met that one.
///
/// Mutation: `reset` leaving which of them met the last failure.
#[test]
fn the_panic_text() {
    let mut t = Timeline::new(ScriptedQueue::new());
    for (k, polled) in [true, false, true, true, false, false]
        .into_iter()
        .enumerate()
    {
        let v = t.issued().get() + 1;
        let ticket = t.source_mut().ticket();
        assert_eq!(t.commit(ticket), tv(v));
        let error = format!("error {k}");
        t.source_mut().fail(v, &error).expect("it runs");
        let (met, text) = if polled {
            (t.try_poll().err(), POLL_TEXT)
        } else {
            (Some(t.latch(Some(tv(v)), error.clone())), WAIT_TEXT)
        };
        assert_eq!(met, Some(Error::GpuFailed));
        assert_eq!(t.panic_text(), format!("{text}{error}"));
        // A later one changes nothing.
        let _ = t.try_poll();
        let _ = t.latch(None, "a later one".to_owned());
        assert_eq!(t.panic_text(), format!("{text}{error}"));
        assert_eq!(t.reset(), Ok(()));
        let lost = format!("{WAIT_TEXT}lost to an earlier failure");
        assert_eq!(t.panic_text(), lost);
        assert!(t.is_lost(tv(v)));
    }
}
