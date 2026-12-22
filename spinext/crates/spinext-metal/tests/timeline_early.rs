// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step f1 of design/019 (Steps, row f1; sections 2, 4 and 6): early
//! flushes in the timeline's model, `spinext_metal::model::timeline`,
//! without the GPU.
//!
//! - Seeded runs as tl1's (`timeline_model.rs`): queue, `early_flush`,
//!   render, `flush()`, release, `raster_value`, `wait_until`, poll,
//!   completions in any order the scripted queue allows, and
//!   `hold_early_set`, so that releases fall at every point of a group
//!   (before its first early flush, between two, after a deferral). After
//!   every operation the rules of section 2 and I9 to I11 are checked
//!   against the model's events, records and state with predicates of
//!   this file's own; the model's `check()` (I1 to I8) runs as well.
//! - By-hand cases with literal values worked from the design's text.
//! - One case not ignored: with no `early_flush` call the model's events
//!   and state are exactly those of the model before f1 (a digest of
//!   seeded runs of the existing operations, taken from the model as
//!   step tl4 left it, `337d551`).
//!
//! Terms as the design's: a *group* is the early flushes since the last
//! flush that was not early, with the flush or render that closes it.
//! Here a group is closed by `render`, by `flush()` (also one that finds
//! nothing queued: section 7, "A closing `flush()` or render that finds
//! nothing queued"), and by `raster_value` of a queued raster (its flush
//! is "a flush that was not early"); `raster_value` of a held raster
//! flushes nothing and closes nothing.
//!
//! Where design/019 is silent the file reads it one way, each place
//! marked `READING`.

use std::panic::{AssertUnwindSafe, catch_unwind};

use spinext_core::RasterId;
use spinext_metal::model::timeline::{
    CompactionRecord, EARLY_SETS, Early, EarlyRecord, Event, Guarded, Model, STAGING_SETS,
    SlotState, TimelineValue,
};

/// SplitMix64: a fixed, seeded sequence.
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in [0, n).
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// True `p` times in 100.
    fn percent(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
}

fn tv(n: u64) -> TimelineValue {
    TimelineValue::new(n)
}

// ---- Reading the events ----

/// The staging-set writes of the last operation: (set, busy-until,
/// completed).
fn staging_writes(m: &Model) -> Vec<(usize, Option<u64>, u64)> {
    m.events()
        .iter()
        .filter_map(|e| match e {
            Event::Write {
                what: Guarded::Staging(i),
                busy_until,
                completed,
            } => Some((*i, busy_until.map(|b| b.get()), completed.get())),
            _ => None,
        })
        .collect()
}

fn waits_in(m: &Model) -> usize {
    m.events()
        .iter()
        .filter(|e| matches!(e, Event::Wait { .. }))
        .count()
}

fn compactions_in(m: &Model) -> usize {
    m.events()
        .iter()
        .filter(|e| matches!(e, Event::Compaction { .. }))
        .count()
}

fn table_writes_in(m: &Model) -> usize {
    m.events()
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::Write {
                    what: Guarded::Table,
                    ..
                }
            )
        })
        .count()
}

fn set_choices_in(m: &Model) -> usize {
    m.events()
        .iter()
        .filter(|e| matches!(e, Event::SetChoice { .. }))
        .count()
}

/// What a compaction due now would wait for to settle (design/014 Q2 (a)
/// as the model's `encode_compaction` computes it): the largest
/// max(ready-at, layout value) over the held rasters not learned and the
/// pending releases.
fn settle_need(m: &Model) -> Option<u64> {
    let layout = m.layout_at();
    let held = m.slots().iter().filter_map(|s| match *s {
        SlotState::Held {
            ready_at,
            learned: false,
            ..
        } => Some(ready_at.max(layout)),
        _ => None,
    });
    let pending = m.pending().iter().map(|p| p.ready_at.max(layout));
    held.chain(pending).max().map(|v| v.get())
}

// ---- The runs ----

#[derive(Clone, Copy, Debug)]
enum Op {
    Queue(u64),
    Early,
    Render { in_place: bool, grow: bool },
    Flush { grow: bool },
    Release(usize),
    RasterValue(usize),
    WaitUntil(u64),
    Poll,
    Finish(u64),
    Hold(usize, bool),
}

/// Weights for queue, early flush, render, flush, release,
/// `raster_value`, `wait_until`, poll, finish, hold.
#[derive(Clone, Copy)]
struct Mix([u64; 10]);

/// Many early flushes a group, so groups reach the cap; frames left
/// running, so early sets are busy and compactions due at a group's
/// start would wait.
const GROUPS: Mix = Mix([24, 20, 7, 2, 16, 2, 2, 3, 22, 2]);
/// Releases and waits: compactions fall due inside groups and at their
/// start, and settle without a wait.
const SETTLED: Mix = Mix([22, 14, 8, 4, 22, 4, 6, 4, 14, 2]);

/// Counts over a test's runs: each state and rule reached.
#[derive(Clone, Debug, Default)]
struct Stats {
    ops: u64,
    /// Early flushes made, by k.
    made: [u64; EARLY_SETS],
    /// Deferred at the cap (k = 4).
    deferred_cap: u64,
    /// Deferred: set k busy (its value not complete), not held.
    deferred_busy: u64,
    /// Deferred: set k held.
    deferred_held: u64,
    /// Deferred: k = 0 and a compaction due whose settling would wait.
    deferred_compaction: u64,
    /// Deferred after a deferral in the group where the guard alone held.
    deferred_group_ended: u64,
    /// k = 0, a compaction due whose settling needs no wait, the table
    /// busy: either outcome taken (READING).
    table_only: u64,
    /// Compactions encoded into a group's first early flush.
    early_compactions: u64,
    /// Compactions by a closing flush of a group without an early flush.
    closing_compactions: u64,
    /// Closing flushes of a group with an early flush, a compaction due.
    carried: u64,
    /// Early flushes made at k ≥ 1 with a compaction due.
    later_with_compaction_due: u64,
    /// Releases before a group's first early flush, between two, after a
    /// deferral.
    release_before: u64,
    release_between: u64,
    release_after_deferral: u64,
    /// Releases inside a group with an early flush that made a
    /// compaction due.
    release_made_due: u64,
    /// Early flushes made at k ≥ 1 after a release in the group.
    made_after_release: u64,
}

/// The test's own record of the groups and the early sets.
#[derive(Clone, Debug, Default)]
struct Groups {
    /// Early flushes made in the open group.
    made: usize,
    /// Whether the open group has deferred.
    deferred: bool,
    /// Whether a release happened in the open group.
    released: bool,
    /// Each early set's busy-until: the value of the last early flush
    /// that wrote it.
    busy: [Option<u64>; EARLY_SETS],
    held: [bool; EARLY_SETS],
    /// The compaction's table: the value of the last compaction.
    table: Option<u64>,
    early_total: usize,
}

struct Ctx {
    seed: u64,
    step: usize,
    op: Op,
}

impl core::fmt::Display for Ctx {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "seed {}, step {}, {:?}", self.seed, self.step, self.op)
    }
}

macro_rules! ensure {
    ($ctx:expr, $cond:expr, $($fmt:tt)+) => {
        if !$cond {
            panic!("{}: {}", $ctx, format!($($fmt)+));
        }
    };
}

/// The model's state before an operation, as far as the rules read it.
struct Before {
    issued: u64,
    queued: usize,
    queued_slots: Vec<u32>,
    compactions: u32,
    compact_pending: bool,
    need: Option<u64>,
    staging: [Option<TimelineValue>; STAGING_SETS],
    frames_target: (Vec<Option<TimelineValue>>, TimelineValue),
    waits: u64,
    blocking: u64,
    early_records: usize,
    compaction_records: usize,
}

fn before(m: &Model) -> Before {
    Before {
        issued: m.issued().get(),
        queued: m.queued_fills(),
        queued_slots: (0..m.slots().len() as u32)
            .filter(|&s| matches!(m.slots()[s as usize], SlotState::Queued { .. }))
            .collect(),
        compactions: m.compactions(),
        compact_pending: m.compact_pending(),
        need: settle_need(m),
        staging: m.staging(),
        frames_target: (m.frames().to_vec(), m.target_ready_at()),
        waits: m.timeline().waits(),
        blocking: m.timeline().blocking_waits(),
        early_records: m.early_records().len(),
        compaction_records: m.compaction_records().len(),
    }
}

fn pick_op(rng: &mut Rng, mix: Mix, m: &Model, known: &[bool]) -> Op {
    let total: u64 = mix.0.iter().sum();
    let mut x = rng.below(total);
    let mut k = 0;
    while x >= mix.0[k] {
        x -= mix.0[k];
        k += 1;
    }
    let live: Vec<usize> = (0..known.len()).filter(|&r| known[r]).collect();
    let any_raster = |rng: &mut Rng| -> Option<usize> {
        (!live.is_empty()).then(|| live[rng.below(live.len() as u64) as usize])
    };
    let unfinished = m.unfinished();
    let size = |rng: &mut Rng| 1 + rng.below(16);
    match k {
        0 => Op::Queue(size(rng)),
        1 if m.queued_fills() > 0 => Op::Early,
        1 => Op::Queue(size(rng)),
        2 => Op::Render {
            in_place: rng.percent(75),
            grow: rng.percent(20),
        },
        3 => Op::Flush {
            grow: rng.percent(20),
        },
        4 => any_raster(rng).map_or(Op::Queue(size(rng)), Op::Release),
        5 => any_raster(rng).map_or(Op::Poll, Op::RasterValue),
        6 => Op::WaitUntil(rng.below(m.issued().get() + 1)),
        7 => Op::Poll,
        8 if unfinished.is_empty() => Op::Poll,
        8 => Op::Finish(unfinished[rng.below(unfinished.len() as u64) as usize].get()),
        _ => Op::Hold(rng.below(EARLY_SETS as u64) as usize, rng.percent(50)),
    }
}

/// An early flush, checked against section 2's guard and I9, I10, I11.
fn check_early(ctx: &Ctx, m: &Model, b: &Before, got: Early, g: &mut Groups, st: &mut Stats) {
    // The guard polls and never waits, made or deferred (I9).
    let c = m.completed().get();
    ensure!(ctx, waits_in(m) == 0, "I9: a wait {:?}", m.events());
    ensure!(
        ctx,
        m.timeline().waits() == b.waits && m.timeline().blocking_waits() == b.blocking,
        "I9: Tally waits {} -> {}",
        b.waits,
        m.timeline().waits()
    );
    // I10: sets 0 and 1 untouched, no choice among them.
    ensure!(ctx, set_choices_in(m) == 0, "I10: a set choice");
    ensure!(
        ctx,
        m.staging() == b.staging,
        "I10: sets 0 and 1 {:?} -> {:?}",
        b.staging,
        m.staging()
    );
    ensure!(
        ctx,
        (m.frames().to_vec(), m.target_ready_at()) == b.frames_target,
        "an early flush moved a frame slot or the target"
    );

    let k = g.made;
    let held = k < EARLY_SETS && g.held[k];
    let busy = k < EARLY_SETS && g.busy[k].is_some_and(|v| v > c);
    let settle_waits = k == 0 && b.compact_pending && b.need.is_some_and(|n| n > c);
    // READING: the guard's "no compaction is due whose settling would
    // wait" is read for the settling (design/014's learn-and-fold wait).
    // A compaction that needs no settling wait but whose table is still
    // busy is not decided by the text: either outcome is accepted, with
    // I9 still required.
    let table_only = k == 0
        && b.compact_pending
        && !settle_waits
        && g.table.is_some_and(|t| t > c)
        && !g.deferred
        && !held
        && !busy;
    let guard = k < EARLY_SETS && !held && !busy && !settle_waits;
    let expect_made = !g.deferred && guard;
    if table_only {
        st.table_only += 1;
    } else {
        ensure!(
            ctx,
            matches!(got, Early::Made(_)) == expect_made,
            "{got:?} at k {k}, completed {c}: group deferred {}, held {held}, set busy until \
             {:?}, compaction due {} needing {:?}",
            g.deferred,
            g.busy.get(k),
            b.compact_pending,
            b.need
        );
    }
    match got {
        Early::Made(v) => {
            let v = v.get();
            ensure!(ctx, k < EARLY_SETS, "early flush {k} made: over the cap");
            ensure!(
                ctx,
                v == b.issued + 1 && m.issued().get() == v,
                "I9: one command buffer: value {v}, issued {} -> {}",
                b.issued,
                m.issued().get()
            );
            ensure!(ctx, m.queued_fills() == 0, "the queue left after a flush");
            for &s in &b.queued_slots {
                ensure!(
                    ctx,
                    matches!(m.slots()[s as usize], SlotState::Held { ready_at, .. } if ready_at.get() == v),
                    "slot {s} after the early flush: {:?}",
                    m.slots()[s as usize]
                );
            }
            // The record (I9: no Tally wait).
            let records = m.early_records();
            ensure!(
                ctx,
                records.len() == b.early_records + 1,
                "early records {} -> {}",
                b.early_records,
                records.len()
            );
            let want = EarlyRecord {
                k,
                value: tv(v),
                tally_waits: 0,
            };
            ensure!(
                ctx,
                records[records.len() - 1] == want,
                "record {:?}, want {want:?}",
                records[records.len() - 1]
            );
            // I10: one write, of early set k, only when free.
            let writes = staging_writes(m);
            let want = vec![(STAGING_SETS + k, g.busy[k], c)];
            ensure!(
                ctx,
                writes.len() == 1
                    && writes[0].0 == want[0].0
                    && writes[0].1 == want[0].1
                    && writes[0].1.is_none_or(|b| b <= writes[0].2),
                "I10: staging writes {writes:?}, want {want:?}"
            );
            // I11 and the compaction rule.
            let encoded = m.compactions() - b.compactions;
            ensure!(
                ctx,
                encoded as usize == compactions_in(m),
                "compactions counted {encoded}, events {}",
                compactions_in(m)
            );
            if k > 0 {
                ensure!(
                    ctx,
                    encoded == 0 && table_writes_in(m) == 0,
                    "I11: early flush {k} of its group compacted"
                );
                // Later early flushes neither compact nor settle.
                ensure!(
                    ctx,
                    !b.compact_pending || m.compact_pending(),
                    "early flush {k} settled the due compaction"
                );
                if b.compact_pending {
                    st.later_with_compaction_due += 1;
                }
                if g.released {
                    st.made_after_release += 1;
                }
            } else if b.compact_pending && !table_only {
                // Due at the group's start: carried by its first flush.
                ensure!(
                    ctx,
                    !m.compact_pending(),
                    "a compaction due at the group's start not carried by its first flush"
                );
            } else if !b.compact_pending {
                ensure!(ctx, encoded == 0, "a compaction not due was encoded");
            }
            let recs = m.compaction_records();
            ensure!(
                ctx,
                recs.len() == b.compaction_records + encoded as usize,
                "compaction records {} -> {}, {encoded} encoded",
                b.compaction_records,
                recs.len()
            );
            if encoded > 0 {
                let want = CompactionRecord {
                    value: tv(v),
                    flush_in_group: 0,
                };
                ensure!(
                    ctx,
                    recs[recs.len() - 1] == want,
                    "I11: record {:?}, want {want:?}",
                    recs[recs.len() - 1]
                );
                g.table = Some(v);
                st.early_compactions += 1;
            }
            g.busy[k] = Some(v);
            g.made += 1;
            g.early_total += 1;
            st.made[k] += 1;
        }
        Early::Deferred => {
            if !table_only {
                if g.deferred {
                    if guard {
                        st.deferred_group_ended += 1;
                    }
                } else if k >= EARLY_SETS {
                    st.deferred_cap += 1;
                } else if held {
                    st.deferred_held += 1;
                } else if busy {
                    st.deferred_busy += 1;
                } else if settle_waits {
                    st.deferred_compaction += 1;
                }
            }
            ensure!(
                ctx,
                m.issued().get() == b.issued,
                "a deferred early flush committed"
            );
            ensure!(
                ctx,
                m.queued_fills() == b.queued,
                "a deferred early flush moved the queue"
            );
            ensure!(
                ctx,
                staging_writes(m).is_empty() && table_writes_in(m) == 0,
                "a deferred early flush wrote: {:?}",
                m.events()
            );
            ensure!(
                ctx,
                m.compactions() == b.compactions,
                "a deferred early flush compacted"
            );
            ensure!(
                ctx,
                m.early_records().len() == b.early_records
                    && m.compaction_records().len() == b.compaction_records,
                "a deferred early flush left a record"
            );
            // A compaction due stays due for the closing flush.
            ensure!(
                ctx,
                !b.compact_pending || m.compact_pending(),
                "a deferred early flush settled the compaction"
            );
            g.deferred = true;
        }
    }
}

/// A flush that is not early: it closes the group. It compacts only if
/// the group made no early flush, into its own command buffer, as the
/// group's first flush (I11); it writes no early set (I10).
fn check_closing(ctx: &Ctx, m: &Model, b: &Before, g: &mut Groups, st: &mut Stats) {
    let encoded = m.compactions() - b.compactions;
    ensure!(
        ctx,
        staging_writes(m).iter().all(|w| w.0 < STAGING_SETS),
        "I10: a closing flush wrote an early set: {:?}",
        staging_writes(m)
    );
    if g.made > 0 {
        ensure!(
            ctx,
            encoded == 0 && compactions_in(m) == 0 && table_writes_in(m) == 0,
            "I11: the closing flush of a group with {} early flushes compacted",
            g.made
        );
        // READING: "Section 2's rule leaves it pending": not settled or
        // cancelled either.
        ensure!(
            ctx,
            !b.compact_pending || m.compact_pending(),
            "the closing flush of a group with an early flush settled the compaction"
        );
        if b.compact_pending {
            st.carried += 1;
        }
    } else if encoded > 0 {
        st.closing_compactions += 1;
        g.table = Some(b.issued + 1);
    }
    let recs = m.compaction_records();
    ensure!(
        ctx,
        recs.len() == b.compaction_records + encoded as usize,
        "compaction records {} -> {}, {encoded} encoded",
        b.compaction_records,
        recs.len()
    );
    for r in &recs[b.compaction_records..] {
        ensure!(
            ctx,
            *r == CompactionRecord {
                value: tv(b.issued + 1),
                flush_in_group: 0
            },
            "I11: closing flush's record {r:?}"
        );
    }
    g.made = 0;
    g.deferred = false;
    g.released = false;
}

/// One run of 200 operations from `seed`.
fn run(seed: u64, mix: Mix, st: &mut Stats) {
    let mut rng = Rng(seed);
    let mut m = Model::new();
    let mut g = Groups::default();
    let mut known: Vec<bool> = Vec::new();
    for step in 0..200 {
        let op = pick_op(&mut rng, mix, &m, &known);
        let ctx = Ctx { seed, step, op };
        let b = before(&m);
        st.ops += 1;
        let mut closes = false;
        match op {
            Op::Queue(size) => {
                let r = m.queue(size);
                ensure!(ctx, r.0 as usize == known.len(), "raster id {r:?}");
                known.push(true);
            }
            Op::Early => {
                let got = m.early_flush();
                check_early(&ctx, &m, &b, got, &mut g, st);
            }
            Op::Render { in_place, grow } => {
                let v = m.render(in_place, grow);
                ensure!(ctx, v.get() == b.issued + 1, "render's value {v:?}");
                closes = true;
            }
            Op::Flush { grow } => {
                m.flush(grow);
                closes = true;
            }
            Op::Release(r) => {
                if g.deferred {
                    st.release_after_deferral += 1;
                } else if g.made > 0 {
                    st.release_between += 1;
                } else {
                    st.release_before += 1;
                }
                m.release(RasterId(r as u32)).unwrap();
                known[r] = false;
                if g.made > 0 && !b.compact_pending && m.compact_pending() {
                    st.release_made_due += 1;
                }
                ensure!(ctx, m.issued().get() == b.issued, "a release committed");
                g.released = true;
            }
            Op::RasterValue(r) => {
                let id = RasterId(r as u32);
                let slot = m.slot_of(id).unwrap();
                closes = matches!(m.slots()[slot as usize], SlotState::Queued { .. });
                m.raster_value(id).unwrap();
            }
            Op::WaitUntil(v) => {
                m.wait_until(tv(v));
            }
            Op::Poll => {
                m.poll();
            }
            Op::Finish(v) => {
                ensure!(ctx, m.finish(tv(v)) == Ok(()), "finish refused");
            }
            Op::Hold(k, held) => {
                m.hold_early_set(k, held);
                g.held[k] = held;
            }
        }
        if closes {
            check_closing(&ctx, &m, &b, &mut g, st);
        } else if !matches!(op, Op::Early | Op::Hold(..)) {
            ensure!(
                ctx,
                m.compactions() == b.compactions && staging_writes(&m).is_empty(),
                "an operation that flushes nothing compacted or wrote a set"
            );
        }
        ensure!(
            ctx,
            m.early_records().len() == g.early_total,
            "early records {}, early flushes made {}",
            m.early_records().len(),
            g.early_total
        );
        ensure!(
            ctx,
            m.compaction_records().len() == m.compactions() as usize,
            "compaction records {}, compactions {}",
            m.compaction_records().len(),
            m.compactions()
        );
        if let Err(v) = m.check() {
            panic!("{ctx}: the model's own check: I{} {}", v.invariant, v.what);
        }
    }
}

/// `n` runs of `mix`; a model panic is reported with its seed.
fn runs(name: &str, base: u64, n: u64, mix: Mix) -> Stats {
    let mut st = Stats::default();
    for seed in base..base + n {
        let r = catch_unwind(AssertUnwindSafe(|| run(seed, mix, &mut st)));
        if let Err(e) = r {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            panic!("{name}: seed {seed}: {msg}");
        }
    }
    println!("{name}: {st:?}");
    st
}

/// Seeded runs, many early flushes a group, frames left running.
///
/// Pins: the guard (k < 4, set k free, a compaction due at k = 0 whose
/// settling would wait), the deferral ending the group, I9 (no wait, one
/// command buffer, `tally_waits` 0), I10 (the k-th made early flush of a
/// group writes `Staging(STAGING_SETS + k)` once, only when free, and
/// nothing else writes an early set; sets 0 and 1 untouched), I11 (every
/// `CompactionRecord` has `flush_in_group` 0; no compaction in a later
/// early flush or in the closing flush of a group with an early flush).
///
/// Wrong models caught: the guard missing (a busy set waited for: I9;
/// or written while busy: I10); k counted over all early flushes, or
/// reset by a release (the record's k, the write's set); the deferral
/// not ending the group's early flushes (`deferred_group_ended`); the cap
/// missing; an early flush writing set 0 or 1.
#[test]
#[ignore = "f1"]
fn seeded_runs_groups() {
    let st = runs("groups", 0x0f10_0000, 1_500, GROUPS);
    assert!(st.made.iter().all(|&n| n > 0), "{st:?}");
    assert!(
        st.deferred_cap > 0 && st.deferred_busy > 0 && st.deferred_held > 0,
        "{st:?}"
    );
    assert!(
        st.deferred_compaction > 0 && st.deferred_group_ended > 0,
        "{st:?}"
    );
    assert!(
        st.release_before > 0 && st.release_between > 0 && st.release_after_deferral > 0,
        "{st:?}"
    );
    assert!(st.made_after_release > 0, "{st:?}");
}

/// Seeded runs, releases and waits: compactions fall due inside groups
/// and at their start.
///
/// Pins as [`seeded_runs_groups`], and the compaction rule: a compaction
/// due at a group's start is carried by its first flush (made without a
/// wait, or deferred and then carried by the closing flush); a release
/// inside a group makes one due that no later early flush and no closing
/// flush encodes.
///
/// Wrong models caught: a compaction allowed on every early flush
/// (`later_with_compaction_due` flushes compact: I11); the closing flush
/// compacting after an early flush (`carried`); a first flush's
/// compaction that would wait not deferring (I9).
#[test]
#[ignore = "f1"]
fn seeded_runs_settled() {
    let st = runs("settled", 0x0f20_0000, 1_500, SETTLED);
    assert!(
        st.early_compactions > 0 && st.closing_compactions > 0,
        "{st:?}"
    );
    assert!(
        st.carried > 0 && st.later_with_compaction_due > 0 && st.release_made_due > 0,
        "{st:?}"
    );
    assert!(st.deferred_compaction > 0, "{st:?}");
    assert!(
        st.release_before > 0 && st.release_between > 0 && st.release_after_deferral > 0,
        "{st:?}"
    );
}

// ---- With no early flush: the model as it was ----

/// FNV-1a, 64 bits.
struct Fnv(u64);

impl Fnv {
    fn add(&mut self, s: &str) {
        for b in s.bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 ^= 0xff;
        self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// The digest of [`digest_runs`] taken from the model as step tl4 left
/// it (`337d551`, design/014's end state, before f1).
const DIGEST_BEFORE_F1: u64 = 0x747f_8fe5_cc24_e1bb;

/// Seeded runs of the existing operations only (tl1's mix: queue,
/// render, flush, release (also of unknown ids), `raster_value`,
/// `wait_until`, poll, completions), digesting after every operation its
/// result, its events and the model's state.
fn digest_runs() -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    for seed in 0x0f30_0000..0x0f30_0000 + 1_000u64 {
        let mut rng = Rng(seed);
        let mut m = Model::new();
        let mut rasters = 0u32;
        for _ in 0..200 {
            let result = match rng.below(100) {
                0..20 => {
                    rasters += 1;
                    format!("{:?}", m.queue(1 + rng.below(16)))
                }
                20..34 => format!("{:?}", m.render(rng.percent(75), rng.percent(20))),
                34..38 => format!("{:?}", m.flush(rng.percent(20))),
                38..56 => {
                    let r = RasterId(rng.below(u64::from(rasters) + 1) as u32);
                    format!("{:?}", m.release(r))
                }
                56..60 => {
                    let r = RasterId(rng.below(u64::from(rasters) + 1) as u32);
                    format!("{:?}", m.raster_value(r))
                }
                60..64 => {
                    let v = tv(rng.below(m.issued().get() + 1));
                    format!("{:?}", m.wait_until(v))
                }
                64..68 => format!("{:?}", m.poll()),
                _ => {
                    let unfinished = m.unfinished();
                    if unfinished.is_empty() {
                        format!("{:?}", m.poll())
                    } else {
                        let v = unfinished[rng.below(unfinished.len() as u64) as usize];
                        format!("{:?}", m.finish(v))
                    }
                }
            };
            h.add(&result);
            h.add(&format!("{:?}", m.events()));
            h.add(&format!(
                "{:?} {:?} {:?} {:?} {:?} {:?}",
                m.issued(),
                m.completed(),
                m.slots(),
                m.free_list(),
                m.pending(),
                m.queued_fills()
            ));
            h.add(&format!(
                "{} {} {} {} {} {:?} {:?} {:?} {:?} {:?} {} {}",
                m.live(),
                m.holes(),
                m.compact_pending(),
                m.compactions(),
                m.grows(),
                m.layout_at(),
                m.staging(),
                m.staging_grown(),
                m.frames(),
                m.target_ready_at(),
                m.timeline().waits(),
                m.timeline().blocking_waits()
            ));
        }
    }
    h.0
}

/// With no `early_flush` call the model's events and state are exactly
/// those of the model before f1, over 1,000 seeded runs of the existing
/// operations. Not ignored: it holds with the skeletons in, and must
/// still hold once f1 builds.
///
/// Wrong models caught: any change to an existing operation's events,
/// waits, staging choice, compaction or state (for example the closing
/// flush's compaction rule applied with no early flush made, or a poll
/// added to `render`).
#[test]
fn no_early_flush_keeps_the_model_before_f1() {
    let got = digest_runs();
    assert_eq!(
        got, DIGEST_BEFORE_F1,
        "digest {got:#018x}, before f1 {DIGEST_BEFORE_F1:#018x}"
    );
}

// ---- By hand ----

fn made(e: Early) -> u64 {
    match e {
        Early::Made(v) => v.get(),
        Early::Deferred => panic!("deferred where an early flush was due"),
    }
}

/// `early_flush` panics on an empty queue, and not on a queue with a
/// fill (section 6: "panics on an empty queue").
///
/// Wrong model caught: an early flush on an empty queue committing an
/// empty command buffer (or deferring).
#[test]
#[ignore = "f1"]
fn early_flush_on_an_empty_queue_panics() {
    let mut m = Model::new();
    m.queue(1);
    assert_eq!(m.early_flush(), Early::Made(tv(1)));
    let r = catch_unwind(AssertUnwindSafe(|| m.early_flush()));
    assert!(r.is_err(), "no panic: {r:?}");
}

/// A waiting caller's frame of five chains: early flushes 0 to 3 write
/// early sets 0 to 3 (`Staging(2)` to `Staging(5)`), each free, none
/// waits; the fifth, with every early set complete, is deferred (the
/// cap) and its fills go to the render. The next group starts again at set 0, which is free once the
/// frame is waited for.
///
/// Wrong models caught: the cap missing (a fifth made); one early set
/// for every flush, or sets 0 and 1 used; k not reset by the closing
/// render.
#[test]
#[ignore = "f1"]
fn four_early_sets_then_the_cap() {
    let mut m = Model::new();
    for k in 0..EARLY_SETS {
        m.queue(2);
        let v = made(m.early_flush());
        assert_eq!(v, k as u64 + 1);
        assert_eq!(
            staging_writes(&m),
            [(STAGING_SETS + k, None, 0)],
            "early flush {k}"
        );
        assert_eq!(waits_in(&m), 0);
        assert_eq!(set_choices_in(&m), 0);
        m.check().unwrap();
    }
    assert_eq!(m.staging(), [None, None], "sets 0 and 1 untouched");
    // Every early set free: the fifth is deferred by the cap alone.
    for v in 1..=4 {
        m.finish(tv(v)).unwrap();
    }
    assert_eq!(m.poll(), tv(4));
    let fifth = m.queue(2);
    assert_eq!(m.early_flush(), Early::Deferred);
    assert_eq!((m.issued(), m.queued_fills()), (tv(4), 1));
    assert!(staging_writes(&m).is_empty());
    let frame = m.render(false, false);
    assert_eq!(frame, tv(5));
    assert_eq!(m.ready_at(fifth), Ok(Some(tv(5))));
    m.check().unwrap();
    assert_eq!(m.timeline().waits(), 1, "the render's own wait only");
    let want: Vec<EarlyRecord> = (0..EARLY_SETS)
        .map(|k| EarlyRecord {
            k,
            value: tv(k as u64 + 1),
            tally_waits: 0,
        })
        .collect();
    assert_eq!(m.early_records(), want.as_slice());

    m.queue(3);
    assert_eq!(made(m.early_flush()), 6);
    assert_eq!(staging_writes(&m), [(STAGING_SETS, Some(1), 5)]);
    assert_eq!(m.early_records().last().unwrap().k, 0);
    assert!(m.compaction_records().is_empty());
}

/// A release inside a group, of a held raster and of a queued fill,
/// does not change which set the next early flush writes.
///
/// Wrong model caught: k kept by a counter that a release resets (the
/// second early flush would write set 0, busy: I10, or wait: I9).
#[test]
#[ignore = "f1"]
fn a_release_inside_a_group_keeps_k() {
    let mut m = Model::new();
    let a = m.queue(3);
    m.queue(4);
    assert_eq!(made(m.early_flush()), 1);
    let c = m.queue(5);
    m.release(c).unwrap();
    m.release(a).unwrap();
    assert_eq!(m.pending().len(), 1, "a released unlearned: pending");
    m.queue(6);
    assert_eq!(made(m.early_flush()), 2);
    assert_eq!(staging_writes(&m), [(STAGING_SETS + 1, None, 0)]);
    assert_eq!(waits_in(&m), 0);
    m.release(RasterId(1)).unwrap();
    m.queue(7);
    assert_eq!(made(m.early_flush()), 3);
    assert_eq!(staging_writes(&m), [(STAGING_SETS + 2, None, 0)]);
    m.check().unwrap();
    let ks: Vec<usize> = m.early_records().iter().map(|r| r.k).collect();
    assert_eq!(ks, [0, 1, 2]);
    assert!(m.early_records().iter().all(|r| r.tally_waits == 0));
}

/// A frame left in flight (not a waiting caller): the next group's
/// first early flush finds early set 0 busy and is deferred without a
/// wait; once deferred, the group makes no early flush even after set 0
/// completes; the render carries the fills. The group after that writes
/// set 0 again.
///
/// Wrong models caught: the guard missing (the flush waits for value 1:
/// I9, or writes set 0 while busy: I10); the deferral not ending the
/// group (the second call is made).
#[test]
#[ignore = "f1"]
fn a_busy_early_set_defers_and_ends_the_group() {
    let mut m = Model::new();
    m.queue(1);
    assert_eq!(made(m.early_flush()), 1);
    m.queue(1);
    assert_eq!(m.render(true, false), tv(2));
    let x = m.queue(2);
    assert_eq!(m.early_flush(), Early::Deferred);
    assert_eq!((m.issued(), waits_in(&m)), (tv(2), 0));
    assert_eq!(m.timeline().waits(), 0);
    assert!(staging_writes(&m).is_empty());
    m.finish(tv(1)).unwrap();
    m.poll();
    m.queue(3);
    assert_eq!(
        m.early_flush(),
        Early::Deferred,
        "set 0 is free now, but the group has deferred"
    );
    assert_eq!(m.issued(), tv(2));
    assert_eq!(m.render(true, false), tv(3));
    assert_eq!(m.ready_at(x), Ok(Some(tv(3))));
    m.check().unwrap();
    m.queue(1);
    assert_eq!(made(m.early_flush()), 4);
    assert_eq!(staging_writes(&m), [(STAGING_SETS, Some(1), 1)]);
    assert_eq!(m.early_records().len(), 2);
}

/// `hold_early_set` defers without a race: set 0 held, the first early
/// flush is deferred and so is the next after the hold is let go; the
/// next group's flush 0 is made and its flush 1 finds set 1 held.
///
/// Wrong models caught: a held set ignored; the deferral not ending the
/// group.
#[test]
#[ignore = "f1"]
fn a_held_early_set_defers() {
    let mut m = Model::new();
    m.hold_early_set(0, true);
    let a = m.queue(1);
    assert_eq!(m.early_flush(), Early::Deferred);
    m.hold_early_set(0, false);
    assert_eq!(m.early_flush(), Early::Deferred);
    assert_eq!(m.render(false, false), tv(1));
    assert_eq!(m.ready_at(a), Ok(Some(tv(1))));
    m.hold_early_set(1, true);
    m.queue(1);
    assert_eq!(made(m.early_flush()), 2);
    m.queue(1);
    assert_eq!(m.early_flush(), Early::Deferred);
    m.hold_early_set(1, false);
    m.queue(1);
    assert_eq!(m.early_flush(), Early::Deferred);
    assert_eq!(m.render(false, false), tv(3));
    assert_eq!(m.early_records().len(), 1);
    assert_eq!(m.timeline().waits(), 2, "the renders' own waits only");
    m.check().unwrap();
}

/// A compaction due at a group's start, settled without a wait (a
/// waiting caller), is carried by the group's first early flush:
/// `CompactionRecord { value: 2, flush_in_group: 0 }`, no wait. The
/// group's second early flush compacts nothing.
///
/// Wrong models caught: the first early flush not compacting (the
/// compaction moved to the render); an early flush deferred for a
/// compaction that needs no wait.
#[test]
#[ignore = "f1"]
fn a_compaction_due_at_the_start_rides_the_first_early_flush() {
    let mut m = Model::new();
    let a = m.queue(10);
    assert_eq!(m.flush(false), Some(tv(1)));
    m.release(a).unwrap();
    assert!(m.compact_pending(), "holes 10 over live 0");
    m.queue(3);
    assert_eq!(made(m.early_flush()), 2);
    assert_eq!(waits_in(&m), 0);
    assert_eq!(compactions_in(&m), 1);
    assert!(!m.compact_pending());
    assert_eq!(
        m.compaction_records(),
        [CompactionRecord {
            value: tv(2),
            flush_in_group: 0
        }]
    );
    assert_eq!(
        m.early_records(),
        [EarlyRecord {
            k: 0,
            value: tv(2),
            tally_waits: 0
        }]
    );
    assert_eq!(m.layout_at(), tv(2));
    m.check().unwrap();
    m.queue(1);
    assert_eq!(made(m.early_flush()), 3);
    assert_eq!(compactions_in(&m), 0);
    m.render(false, false);
    assert_eq!(m.compactions(), 1);
    assert_eq!(m.compaction_records().len(), 1);
    m.check().unwrap();
}

/// A compaction due at a group's start whose settling would wait (a
/// frame in flight holds an unlearned raster): the first early flush is
/// deferred without a wait; the render, the closing flush of a group
/// with no early flush made, compacts with design/014's wait.
///
/// Wrong model caught: a first flush's compaction that would wait not
/// deferring (I9: a wait for value 2).
#[test]
#[ignore = "f1"]
fn a_compaction_that_would_wait_defers_the_first_early_flush() {
    let mut m = Model::new();
    let a = m.queue(10);
    assert_eq!(m.flush(false), Some(tv(1)));
    m.queue(2);
    assert_eq!(m.render(true, false), tv(2));
    m.release(a).unwrap();
    assert!(m.compact_pending());
    m.queue(1);
    assert_eq!(m.early_flush(), Early::Deferred);
    assert_eq!((m.issued(), waits_in(&m)), (tv(2), 0));
    assert!(m.compact_pending());
    m.queue(1);
    assert_eq!(m.early_flush(), Early::Deferred);
    assert_eq!(m.render(true, false), tv(3));
    assert!(m.events().iter().any(|e| matches!(
        e,
        Event::Wait { value, .. } if *value == tv(2)
    )));
    assert_eq!(
        m.compaction_records(),
        [CompactionRecord {
            value: tv(3),
            flush_in_group: 0
        }]
    );
    assert!(m.early_records().is_empty());
    m.check().unwrap();
}

/// design/019's "Release between two T1s": a release after a group's
/// first early flush makes a compaction due at once (the group's raster
/// is not learned); the second early flush is made, waits for nothing
/// and compacts nothing; the closing render compacts nothing; the next
/// group's first early flush compacts, `flush_in_group` 0.
///
/// Wrong models caught: a compaction allowed on every early flush (the
/// second would compact, after a wait for value 2); the closing flush
/// compacting after an early flush; a second early flush deferred for a
/// compaction.
#[test]
#[ignore = "f1"]
fn a_release_between_two_early_flushes_waits_for_the_next_group() {
    let mut m = Model::new();
    let a = m.queue(10);
    assert_eq!(m.flush(false), Some(tv(1)));
    m.queue(2);
    assert_eq!(made(m.early_flush()), 2);
    assert!(!m.compact_pending());
    m.release(a).unwrap();
    assert!(m.compact_pending(), "holes 10 over live 0, value 2 running");
    m.queue(1);
    assert_eq!(made(m.early_flush()), 3);
    assert_eq!(
        (waits_in(&m), compactions_in(&m), m.compactions()),
        (0, 0, 0)
    );
    assert!(m.compact_pending());
    assert_eq!(staging_writes(&m), [(STAGING_SETS + 1, None, 1)]);
    assert_eq!(m.render(true, false), tv(4));
    assert_eq!((waits_in(&m), m.compactions()), (0, 0));
    assert!(m.compact_pending(), "carried to the next group");
    assert!(m.compaction_records().is_empty());
    m.check().unwrap();
    m.wait_until(tv(4));
    m.queue(1);
    assert_eq!(made(m.early_flush()), 5);
    assert_eq!((waits_in(&m), m.compactions()), (0, 1));
    assert_eq!(
        m.compaction_records(),
        [CompactionRecord {
            value: tv(5),
            flush_in_group: 0
        }]
    );
    m.check().unwrap();
}
