// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step tl1 of design/014 ("Testing plan", item "Model (tl1)"): the
//! timeline's model, `spinext_metal::model::timeline`, without the GPU.
//!
//! - Seeded state-machine runs: 200 operations per seed, 10,000 seeds per
//!   test, over queue, render (in place or not, with and without
//!   growth), `flush()`, release, `raster_value`, `wait_until`, poll and
//!   completions delivered in any order the scripted queue allows (and
//!   refused ones). After every operation the model is compared with a
//!   [`Shadow`] of this file's own, written from design/014's text: which
//!   values finished, every header slot's state, the free list, the
//!   pending releases, live and holes, the layout value, each staging
//!   set's, frame slot's and the table's busy-until, the target's
//!   ready-at, the waits made and the staging choices. I1 to I8 are
//!   checked against the shadow and the operation's recorded events with
//!   predicates of this file's own; the model's `check()` runs as well.
//! - By-hand cases with literal values worked from the design's text.
//!
//! Step tl4-t restated the release rule as amended (D-71, Q1 (b)): a
//! queued fill's release drops it from the queue (nothing committed, no
//! wait, its slot back on the free list without a fold), so the runs no
//! longer skip a release, and pending releases are settled (waited for,
//! learned and folded) before a compaction is encoded (Q2 (a)), so a
//! fold never follows a compaction that the pending raster was released
//! before. The model in `src/model/timeline.rs` follows that rule; no
//! test here is ignored.
//!
//! Where design/014 is silent the file reads it one way, each place
//! marked `READING`.
//!
//! Mutations checked are named on the tests that caught them; the two
//! of the testing plan new at tl4 ("a queued fill's release committing a
//! flush", "a compaction encoded with a release pending") are the old
//! model's rule, which the tests marked `tl4` fail today.

use std::panic::{AssertUnwindSafe, catch_unwind};

use spinext_core::{Error, RasterId};
use spinext_metal::model::timeline::{
    Event, Guarded, Model, PendingRelease, PoolRead, QueueError, STAGING_SETS, ScriptedQueue,
    SlotState, Timeline, TimelineValue,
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

/// The value `n` (the model gives no constructor but `ZERO` and `next`).
fn tv(n: u64) -> TimelineValue {
    let mut v = TimelineValue::ZERO;
    for _ in 0..n {
        v = v.next();
    }
    v
}

// ---- The shadow ----

/// A header slot's state in the shadow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Queued {
        size: u64,
    },
    Held {
        size: u64,
        ready_at: u64,
        learned: bool,
    },
    Pending {
        size: u64,
        ready_at: u64,
        learned: bool,
    },
    Free,
}

fn from_model(s: &SlotState) -> Slot {
    match *s {
        SlotState::Queued { size } => Slot::Queued { size },
        SlotState::Held {
            size,
            ready_at,
            learned,
        } => Slot::Held {
            size,
            ready_at: ready_at.get(),
            learned,
        },
        SlotState::Pending {
            size,
            ready_at,
            learned,
        } => Slot::Pending {
            size,
            ready_at: ready_at.get(),
            learned,
        },
        SlotState::Free => Slot::Free,
    }
}

/// Counts over a test's runs.
#[derive(Clone, Debug, Default)]
struct Stats {
    ops: u64,
    releases_tried: u64,
    /// Releases of a queued fill: each a drop.
    releases_of_queued: u64,
    /// Drops after which the queue still held a fill.
    drops_leaving_a_queue: u64,
    /// Drops made while a value was in flight.
    drops_in_flight: u64,
    pending_recorded: u64,
    pending_folded: u64,
    compactions: u64,
    compactions_after_wait: u64,
    cancelled_compactions: u64,
    /// Pending releases folded while a compaction was being encoded.
    settled_at_compaction: u64,
    /// Compactions whose wait was due to a pending release alone.
    waits_for_pending_alone: u64,
    both_sets_busy: u64,
    set1_chosen: u64,
    grows: u64,
    raster_values: u64,
    unknown_raster: u64,
    refused_finishes: u64,
    blocking_waits: u64,
    out_of_order_finishes: u64,
}

/// What an operation did to the pool that the order matters for: a fold
/// and a compaction, in the order they happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ev {
    Fold(u32, u64),
    Compaction,
}

/// The renderer's bookkeeping as design/014 states it, kept by this
/// file. Values are plain `u64`s; `fin[v - 1]` is whether value v has
/// been seen finished by the queue (delivered by the test or waited).
#[derive(Clone, Debug, Default)]
struct Shadow {
    fin: Vec<bool>,
    issued: u64,
    /// Completed as last seen by a poll.
    seen: u64,
    slots: Vec<Slot>,
    rasters: Vec<Option<u32>>,
    free: Vec<u32>,
    queue: Vec<u32>,
    /// (slot, ready-at, bound).
    pending: Vec<(u32, u64, u64)>,
    released: Vec<u32>,
    /// Times each slot entered the free list: by a fold, or by its fill's
    /// drop from the queue (I5).
    freed: Vec<u32>,
    live: u64,
    holes: u64,
    folds_since_compaction: Vec<u64>,
    compact_pending: bool,
    layout: u64,
    last_writer: u64,
    staging: [Option<u64>; STAGING_SETS],
    grown: [bool; STAGING_SETS],
    table: Option<u64>,
    frames: [Option<u64>; 2],
    target: u64,
    compactions: u32,
    grows: u32,
    waits_total: u64,
    blocked: u64,
    // The current operation's record.
    waits: Vec<u64>,
    choices: Vec<(usize, u64)>,
    evs: Vec<Ev>,
    compactions_now: u32,
    stats: Stats,
}

impl Shadow {
    fn begin(&mut self) {
        self.waits.clear();
        self.choices.clear();
        self.evs.clear();
        self.compactions_now = 0;
    }

    /// The largest v with every value up to v finished.
    fn prefix(&self) -> u64 {
        self.fin.iter().take_while(|f| **f).count() as u64
    }

    fn poll(&mut self) -> u64 {
        self.seen = self.prefix();
        self.seen
    }

    /// `wait_until(v)`: every value up to v becomes finished; one Tally
    /// wait; blocking if v was not complete.
    fn wait(&mut self, v: u64) {
        assert!(v <= self.issued, "shadow: wait above issued");
        self.waits_total += 1;
        if v > self.prefix() {
            self.blocked += 1;
            self.stats.blocking_waits += 1;
        }
        for f in &mut self.fin[..v as usize] {
            *f = true;
        }
        self.seen = self.prefix();
        self.waits.push(v);
    }

    fn finish(&mut self, v: u64) {
        if v > self.prefix() + 1 {
            self.stats.out_of_order_finishes += 1;
        }
        self.fin[v as usize - 1] = true;
    }

    fn queue(&mut self, size: u64) -> usize {
        let slot = match self.free.pop() {
            Some(s) => {
                self.slots[s as usize] = Slot::Queued { size };
                s
            }
            None => {
                self.slots.push(Slot::Queued { size });
                self.released.push(0);
                self.freed.push(0);
                (self.slots.len() - 1) as u32
            }
        };
        self.queue.push(slot);
        self.rasters.push(Some(slot));
        self.rasters.len() - 1
    }

    /// Learns, without waiting, every unlearned held or pending slot
    /// whose ready-at and the layout value are complete.
    fn learn_all(&mut self) {
        let c = self.poll();
        for i in 0..self.slots.len() {
            match &mut self.slots[i] {
                Slot::Held {
                    size,
                    ready_at,
                    learned,
                } if !*learned && (*ready_at).max(self.layout) <= c => {
                    *learned = true;
                    self.live += *size;
                }
                Slot::Pending {
                    ready_at, learned, ..
                } if !*learned && (*ready_at).max(self.layout) <= c => {
                    *learned = true;
                }
                _ => {}
            }
        }
    }

    fn fold(&mut self, slot: u32, size: u64) {
        self.slots[slot as usize] = Slot::Free;
        self.freed[slot as usize] += 1;
        self.free.push(slot);
        self.holes += size;
        self.folds_since_compaction.push(size);
        if self.holes > self.live {
            self.compact_pending = true;
        }
        self.evs.push(Ev::Fold(slot, size));
    }

    fn fold_pending(&mut self) {
        let c = self.seen;
        let mut kept = Vec::new();
        for p in std::mem::take(&mut self.pending) {
            match self.slots[p.0 as usize] {
                Slot::Pending {
                    size,
                    ready_at,
                    learned: true,
                } if ready_at.max(self.layout) <= c => {
                    self.stats.pending_folded += 1;
                    self.fold(p.0, size);
                }
                _ => kept.push(p),
            }
        }
        self.pending = kept;
    }

    /// Q2 (a) with the pending releases settled ("Release, fold and
    /// reuse", the bullet "Pending releases at a compaction"): one wait
    /// until the largest max(writer's value, layout value) over the
    /// unlearned held rasters and the pending releases, then learn, fold
    /// every pending release, re-check the threshold, wait for the table
    /// if busy, compact.
    fn compaction(&mut self) -> bool {
        self.learn_all();
        let held = self
            .slots
            .iter()
            .filter_map(|s| match *s {
                Slot::Held {
                    ready_at,
                    learned: false,
                    ..
                } => Some(ready_at.max(self.layout)),
                _ => None,
            })
            .max();
        let pending = self.pending.iter().map(|p| p.1.max(self.layout)).max();
        let need = held.max(pending);
        // READING: the wait is made only when its value is not complete
        // (after the poll of the learning above). An unlearned held
        // raster's value never is, so for held rasters alone this is the
        // wait design/014 names; a pending release learned earlier whose
        // value and the layout value are complete now is folded below
        // without a wait.
        let waited = need.is_some_and(|n| n > self.seen);
        if waited {
            if held.is_none_or(|h| h <= self.seen) {
                self.stats.waits_for_pending_alone += 1;
            }
            self.wait(need.unwrap());
            self.learn_all();
        }
        // READING: the pending releases are folded in one pass after the
        // wait, oldest first, as `fold_pending` folds them anywhere.
        let before = self.pending.len();
        self.fold_pending();
        assert!(
            self.pending.is_empty(),
            "shadow: a pending release not folded at a compaction"
        );
        self.stats.settled_at_compaction += before as u64;
        if self.holes <= self.live {
            self.compact_pending = false;
            self.stats.cancelled_compactions += 1;
            return false;
        }
        if let Some(b) = self.table
            && b > self.seen
        {
            self.wait(b);
        }
        // I2 for the table, I6 for the compaction, at the moment.
        assert!(self.table.is_none_or(|b| b <= self.prefix()));
        assert!(
            !self
                .slots
                .iter()
                .any(|s| matches!(s, Slot::Held { learned: false, .. })),
            "shadow: a held raster unlearned at a compaction"
        );
        // I6's second clause: no release pending.
        assert!(
            !self.slots.iter().any(|s| matches!(s, Slot::Pending { .. })),
            "shadow: a release pending at a compaction"
        );
        self.holes = 0;
        self.folds_since_compaction.clear();
        self.compact_pending = false;
        self.compactions += 1;
        self.compactions_now += 1;
        self.evs.push(Ev::Compaction);
        self.stats.compactions += 1;
        if waited {
            self.stats.compactions_after_wait += 1;
        }
        true
    }

    /// Q3 (a): the first free set by index; both busy, one wait for the
    /// older.
    fn choose_set(&mut self) -> usize {
        let c = self.poll();
        let chosen = match (0..STAGING_SETS).find(|&i| self.staging[i].is_none_or(|b| b <= c)) {
            Some(i) => {
                self.choices.push((i, 0));
                i
            }
            None => {
                let older = if self.staging[0] < self.staging[1] {
                    0
                } else {
                    1
                };
                let before = self.blocked;
                self.wait(self.staging[older].unwrap());
                self.choices.push((older, self.blocked - before));
                self.stats.both_sets_busy += 1;
                older
            }
        };
        assert!(self.staging[chosen].is_none_or(|b| b <= self.prefix()));
        if chosen == 1 {
            self.stats.set1_chosen += 1;
        }
        self.grown[chosen] = true;
        chosen
    }

    fn encode_flush(&mut self) -> (bool, Option<usize>) {
        let compacts = self.compact_pending && self.compaction();
        let set = (!self.queue.is_empty()).then(|| self.choose_set());
        (compacts, set)
    }

    fn commit(&mut self, compacts: bool, set: Option<usize>, grow: bool) -> u64 {
        self.issued += 1;
        self.fin.push(false);
        let v = self.issued;
        if compacts {
            self.layout = v;
            self.table = Some(v);
            self.last_writer = v;
        }
        if let Some(s) = set {
            self.staging[s] = Some(v);
            for slot in std::mem::take(&mut self.queue) {
                let Slot::Queued { size } = self.slots[slot as usize] else {
                    panic!("shadow: a queued slot not queued");
                };
                self.slots[slot as usize] = Slot::Held {
                    size,
                    ready_at: v,
                    learned: false,
                };
            }
            self.last_writer = v;
            if grow {
                self.layout = v;
                self.grows += 1;
                self.stats.grows += 1;
            }
        }
        v
    }

    fn flush_apart(&mut self, grow: bool) -> Option<u64> {
        if self.queue.is_empty() && !self.compact_pending {
            return None;
        }
        let (c, s) = self.encode_flush();
        Some(self.commit(c, s, grow))
    }

    fn render(&mut self, in_place: bool, grow: bool) -> u64 {
        let c = self.poll();
        let i = (0..2)
            .find(|&i| self.frames[i].is_none_or(|b| b <= c))
            .unwrap_or(if self.frames[0] < self.frames[1] {
                0
            } else {
                1
            });
        if let Some(b) = self.frames[i] {
            self.wait(b);
        }
        self.frames[i] = None;
        let (compacts, set) = self.encode_flush();
        let v = self.commit(compacts, set, grow);
        self.frames[i] = Some(v);
        self.target = v;
        if !in_place {
            let mut held: Vec<u64> = self.frames.iter().flatten().copied().collect();
            held.sort();
            for b in held {
                self.wait(b);
            }
            self.frames = [None; 2];
        }
        v
    }

    fn flush(&mut self, grow: bool) -> Option<u64> {
        let value = self.flush_apart(grow);
        let last = value.unwrap_or(self.last_writer);
        if last > self.seen {
            self.wait(last);
        }
        self.learn_all();
        self.fold_pending();
        value
    }

    /// `release` (D-71, Q1 (b)): never waits, never commits. A release is
    /// a fold point: what is complete is learned and the pending releases
    /// that can fold do, then the raster's own slot is handled.
    ///
    /// READING: a queued fill's release learns and folds as any release
    /// does (design/014 lists "the next `release`" among the fold points
    /// without excepting a drop), and before its slot goes on the free
    /// list, so that the dropped slot is the next one taken (the testing
    /// plan's "its slot the next fill's").
    fn release(&mut self, r: usize) -> Option<()> {
        let slot = self.rasters.get(r).copied().flatten()?;
        self.rasters[r] = None;
        self.released[slot as usize] += 1;
        self.learn_all();
        self.fold_pending();
        match self.slots[slot as usize] {
            Slot::Queued { .. } => {
                // Dropped: out of the queue, free without a fold (no size
                // of it entered live or the holes).
                self.stats.releases_of_queued += 1;
                if self.issued > self.seen {
                    self.stats.drops_in_flight += 1;
                }
                let at = self
                    .queue
                    .iter()
                    .position(|&s| s == slot)
                    .expect("shadow: a queued slot in the queue");
                self.queue.remove(at);
                if !self.queue.is_empty() {
                    self.stats.drops_leaving_a_queue += 1;
                }
                self.slots[slot as usize] = Slot::Free;
                self.freed[slot as usize] += 1;
                self.free.push(slot);
            }
            Slot::Held {
                size,
                learned: true,
                ..
            } => {
                self.live -= size;
                self.fold(slot, size);
            }
            Slot::Held {
                size,
                ready_at,
                learned: false,
            } => {
                self.slots[slot as usize] = Slot::Pending {
                    size,
                    ready_at,
                    learned: false,
                };
                self.pending.push((slot, ready_at, self.issued));
                self.stats.pending_recorded += 1;
            }
            s => panic!("shadow: a released raster's slot is {s:?}"),
        }
        Some(())
    }

    fn raster_value(&mut self, r: usize) -> Option<u64> {
        let slot = self.rasters.get(r).copied().flatten()?;
        if matches!(self.slots[slot as usize], Slot::Queued { .. }) {
            self.flush_apart(false);
        }
        let Slot::Held { ready_at, .. } = self.slots[slot as usize] else {
            panic!("shadow: a flushed raster not held");
        };
        self.wait(ready_at.max(self.layout));
        self.learn_all();
        let Slot::Held {
            size,
            learned: true,
            ..
        } = self.slots[slot as usize]
        else {
            panic!("shadow: a raster not learned after raster_value's wait");
        };
        self.fold_pending();
        Some(size)
    }
}

// ---- The runs ----

#[derive(Clone, Copy, Debug)]
enum Op {
    Queue(u64),
    Render { in_place: bool, grow: bool },
    Flush { grow: bool },
    Release(usize),
    RasterValue(usize),
    WaitUntil(u64),
    Poll,
    Finish(u64),
    FinishRefused(u64),
}

/// An operation mix: weights for queue, render, flush, release,
/// `raster_value`, `wait_until`, poll, finish, refused finish.
#[derive(Clone, Copy)]
struct Mix([u64; 9]);

/// Balanced: every operation, waits now and then.
const BALANCED: Mix = Mix([20, 14, 4, 18, 4, 4, 4, 30, 2]);
/// Churn: queue, render in place and release while frames run; few
/// waits, so rasters stay unlearned and releases pend.
const CHURN: Mix = Mix([24, 16, 1, 26, 1, 1, 3, 27, 1]);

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

fn pick_op(rng: &mut Rng, mix: Mix, sh: &Shadow) -> Op {
    let total: u64 = mix.0.iter().sum();
    let mut x = rng.below(total);
    let mut k = 0;
    while x >= mix.0[k] {
        x -= mix.0[k];
        k += 1;
    }
    let live: Vec<usize> = (0..sh.rasters.len())
        .filter(|&r| sh.rasters[r].is_some())
        .collect();
    let any_raster = |rng: &mut Rng| -> Option<usize> {
        if !sh.rasters.is_empty() && rng.percent(5) {
            return Some(rng.below(sh.rasters.len() as u64 + 1) as usize);
        }
        (!live.is_empty()).then(|| live[rng.below(live.len() as u64) as usize])
    };
    let unfinished: Vec<u64> = (1..=sh.issued)
        .filter(|&v| !sh.fin[v as usize - 1])
        .collect();
    match k {
        0 => Op::Queue(1 + rng.below(16)),
        1 => Op::Render {
            in_place: rng.percent(75),
            grow: rng.percent(20),
        },
        2 => Op::Flush {
            grow: rng.percent(20),
        },
        3 => any_raster(rng).map_or(Op::Queue(1 + rng.below(16)), Op::Release),
        4 => any_raster(rng).map_or(Op::Poll, Op::RasterValue),
        5 => Op::WaitUntil(rng.below(sh.issued + 1)),
        6 => Op::Poll,
        7 => {
            if unfinished.is_empty() {
                Op::Poll
            } else {
                Op::Finish(unfinished[rng.below(unfinished.len() as u64) as usize])
            }
        }
        _ => {
            let finished: Vec<u64> = (1..=sh.issued)
                .filter(|&v| sh.fin[v as usize - 1])
                .collect();
            if finished.is_empty() || rng.percent(50) {
                Op::FinishRefused(sh.issued + 1)
            } else {
                Op::FinishRefused(finished[rng.below(finished.len() as u64) as usize])
            }
        }
    }
}

/// Compares the model with the shadow after `ctx.op`, and checks I1 to I8
/// with this file's predicates.
fn compare(ctx: &Ctx, m: &Model, sh: &Shadow, prev_completed: u64, prev_waits: u64) {
    let issued = m.issued().get();
    let completed = m.completed().get();
    ensure!(
        ctx,
        issued == sh.issued,
        "issued {issued}, shadow {}",
        sh.issued
    );

    // I1: against the shadow's finished values. Completed is what the
    // last poll saw (queue and a completion do not poll); after every
    // operation that polls by definition, it is the finished prefix.
    ensure!(
        ctx,
        completed == sh.seen,
        "completed {completed}, shadow's last poll {}",
        sh.seen
    );
    if matches!(
        ctx.op,
        Op::Render { .. } | Op::Flush { .. } | Op::Poll | Op::WaitUntil(_)
    ) {
        ensure!(
            ctx,
            completed == sh.prefix(),
            "completed {completed}, shadow's finished prefix {}",
            sh.prefix()
        );
    }
    if matches!(ctx.op, Op::Queue(_) | Op::Finish(_) | Op::FinishRefused(_)) {
        ensure!(
            ctx,
            completed == prev_completed,
            "completed moved without a poll"
        );
    }
    ensure!(ctx, completed <= issued, "I1: completed above issued");
    ensure!(ctx, completed >= prev_completed, "I1: completed fell");
    ensure!(
        ctx,
        sh.fin[..completed as usize].iter().all(|f| *f),
        "I1: completed {completed} over a value not finished (shadow {:?})",
        sh.fin
    );
    let queue = m.timeline().source();
    for v in 1..=issued {
        ensure!(
            ctx,
            queue.is_finished(v) == sh.fin[v as usize - 1],
            "value {v}: queue finished {}, shadow {}",
            queue.is_finished(v),
            sh.fin[v as usize - 1]
        );
    }
    let in_flight: Vec<u64> = m.timeline().in_flight().map(|v| v.get()).collect();
    let expected: Vec<u64> = (completed + 1..=issued).collect();
    ensure!(
        ctx,
        in_flight == expected,
        "in flight {in_flight:?}, expected {expected:?}"
    );

    // The slots and lists.
    let slots: Vec<Slot> = m.slots().iter().map(from_model).collect();
    ensure!(
        ctx,
        slots == sh.slots,
        "slots {slots:?}, shadow {:?}",
        sh.slots
    );
    ensure!(
        ctx,
        m.free_list() == sh.free.as_slice(),
        "free list {:?}, shadow {:?}",
        m.free_list(),
        sh.free
    );
    let pending: Vec<(u32, u64, u64)> = m
        .pending()
        .iter()
        .map(|p| (p.slot, p.ready_at.get(), p.bound.get()))
        .collect();
    ensure!(
        ctx,
        pending == sh.pending,
        "pending {pending:?}, shadow {:?}",
        sh.pending
    );
    ensure!(ctx, m.queued_fills() == sh.queue.len(), "queued fills");
    ensure!(
        ctx,
        (m.live(), m.holes(), m.compact_pending()) == (sh.live, sh.holes, sh.compact_pending),
        "live, holes, compact pending: {:?}, shadow {:?}",
        (m.live(), m.holes(), m.compact_pending()),
        (sh.live, sh.holes, sh.compact_pending)
    );
    ensure!(
        ctx,
        (m.compactions(), m.grows(), m.layout_at().get()) == (sh.compactions, sh.grows, sh.layout),
        "compactions, grows, layout: {:?}, shadow {:?}",
        (m.compactions(), m.grows(), m.layout_at().get()),
        (sh.compactions, sh.grows, sh.layout)
    );
    let staging = m.staging().map(|b| b.map(|v| v.get()));
    ensure!(
        ctx,
        staging == sh.staging && m.staging_grown() == sh.grown,
        "staging {staging:?} grown {:?}, shadow {:?} {:?}",
        m.staging_grown(),
        sh.staging,
        sh.grown
    );
    let frames = m.frames().map(|b| b.map(|v| v.get()));
    ensure!(
        ctx,
        frames == sh.frames,
        "frames {frames:?}, shadow {:?}",
        sh.frames
    );
    ensure!(
        ctx,
        m.target_ready_at().get() == sh.target,
        "target ready at {:?}, shadow {}",
        m.target_ready_at(),
        sh.target
    );
    for (r, s) in sh.rasters.iter().enumerate() {
        let id = RasterId(r as u32);
        match s {
            Some(slot) => {
                ensure!(ctx, m.slot_of(id) == Ok(*slot), "raster {r}'s slot");
                let ready = match sh.slots[*slot as usize] {
                    Slot::Queued { .. } => None,
                    Slot::Held { ready_at, .. } => Some(ready_at),
                    other => panic!("{ctx}: raster {r} named slot {other:?}"),
                };
                ensure!(
                    ctx,
                    m.ready_at(id).map(|o| o.map(|v| v.get())) == Ok(ready),
                    "raster {r}'s ready-at {:?}, shadow {ready:?}",
                    m.ready_at(id)
                );
            }
            None => ensure!(ctx, m.slot_of(id).is_err(), "released raster {r} known"),
        }
    }

    // I5: each slot in exactly one state; the lists agree; it enters the
    // free list once per release, by a fold or by its fill's drop.
    let mut on_free = vec![0u32; slots.len()];
    for &s in m.free_list() {
        on_free[s as usize] += 1;
    }
    let mut on_pending = vec![0u32; slots.len()];
    for p in m.pending() {
        on_pending[p.slot as usize] += 1;
    }
    for (i, s) in slots.iter().enumerate() {
        let (want_free, want_pending, freed) = match s {
            Slot::Free => (1, 0, sh.released[i]),
            Slot::Pending { .. } => (0, 1, sh.released[i] - 1),
            _ => (0, 0, sh.released[i]),
        };
        ensure!(
            ctx,
            on_free[i] == want_free && on_pending[i] == want_pending && sh.freed[i] == freed,
            "I5: slot {i} {s:?} on free list {}, pending {}, released {}, freed {}",
            on_free[i],
            on_pending[i],
            sh.released[i],
            sh.freed[i]
        );
    }

    // I6: live and holes.
    let held: u64 = slots
        .iter()
        .map(|s| match s {
            Slot::Held {
                size,
                learned: true,
                ..
            } => *size,
            _ => 0,
        })
        .sum();
    let folded: u64 = sh.folds_since_compaction.iter().sum();
    ensure!(
        ctx,
        m.live() == held && m.holes() == folded,
        "I6: live {} holes {}, held learned {held}, folded since compaction {folded}",
        m.live(),
        m.holes()
    );

    // The events: waits, choices, writes, reads, folds, compactions.
    let mut waits = Vec::new();
    let mut choices = Vec::new();
    let mut evs = Vec::new();
    let mut compactions = 0;
    let mut release_events = 0;
    for e in m.events() {
        match e {
            Event::Wait {
                value,
                completed,
                tally,
                ..
            } => {
                // I8.
                ensure!(
                    ctx,
                    completed >= value && *tally == 1,
                    "I8: wait for {value:?} returned at {completed:?}, {tally} tally waits"
                );
                waits.push(value.get());
            }
            Event::Write {
                what,
                busy_until,
                completed,
            } => {
                // I2.
                ensure!(
                    ctx,
                    busy_until.is_none_or(|b| b <= *completed) && completed.get() <= sh.prefix(),
                    "I2: {what:?} written at {completed:?} busy until {busy_until:?}"
                );
                if let Guarded::Frame(i) = what {
                    ensure!(ctx, *i < 2, "frame slot {i}");
                }
            }
            Event::Read {
                what,
                ready_at,
                layout_at,
                completed,
            } => {
                // I3.
                ensure!(
                    ctx,
                    (*ready_at).max(*layout_at) <= *completed && completed.get() <= sh.prefix(),
                    "I3: {what:?} read at {completed:?}, ready at {ready_at:?}, layout {layout_at:?}"
                );
                if let PoolRead::Entries(slot) = what {
                    ensure!(
                        ctx,
                        matches!(ctx.op, Op::RasterValue(_)),
                        "entries of {slot} read outside raster_value"
                    );
                }
            }
            Event::SetChoice {
                busy,
                completed,
                chosen,
                blocking_waits,
            } => {
                // I7: the first free by index, else the older after one
                // blocking wait.
                let first_free =
                    (0..STAGING_SETS).find(|&i| busy[i].is_none_or(|b| b <= *completed));
                let ok = match first_free {
                    Some(i) => *chosen == i && *blocking_waits == 0,
                    None => busy[*chosen] < busy[1 - *chosen] && *blocking_waits == 1,
                };
                ensure!(
                    ctx,
                    ok,
                    "I7: set {chosen} chosen at {completed:?} with {busy:?}, {blocking_waits} blocking"
                );
                choices.push((*chosen, *blocking_waits));
            }
            Event::Compaction { unlearned_held } => {
                ensure!(
                    ctx,
                    *unlearned_held == 0,
                    "I6: compaction with {unlearned_held} held unlearned"
                );
                compactions += 1;
                evs.push(Ev::Compaction);
            }
            Event::Release {
                tally,
                blocking_waits,
            } => {
                ensure!(
                    ctx,
                    *tally == 0 && *blocking_waits == 0,
                    "I4: release made {tally} waits, {blocking_waits} blocking"
                );
                release_events += 1;
            }
            Event::Fold { slot, size } => evs.push(Ev::Fold(*slot, *size)),
            Event::Poll { .. } => {}
        }
    }
    ensure!(
        ctx,
        waits == sh.waits,
        "waits {waits:?}, shadow {:?}",
        sh.waits
    );
    ensure!(
        ctx,
        choices == sh.choices,
        "set choices {choices:?}, shadow {:?}",
        sh.choices
    );
    // The folds and compactions in order: a pending release is folded
    // before a compaction is encoded, never after it.
    ensure!(
        ctx,
        evs == sh.evs,
        "folds and compactions {evs:?}, shadow {:?}",
        sh.evs
    );
    ensure!(
        ctx,
        compactions == sh.compactions_now,
        "compactions this operation {compactions}, shadow {}",
        sh.compactions_now
    );
    ensure!(
        ctx,
        m.timeline().waits() == sh.waits_total && m.timeline().blocking_waits() == sh.blocked,
        "Tally waits {} blocking {}, shadow {} {}",
        m.timeline().waits(),
        m.timeline().blocking_waits(),
        sh.waits_total,
        sh.blocked
    );
    match ctx.op {
        Op::Release(_) => {
            // I4, by the counter as well as the event.
            ensure!(
                ctx,
                m.timeline().waits() == prev_waits,
                "I4: a release counted a Tally wait"
            );
            ensure!(ctx, release_events <= 1, "release events");
        }
        Op::WaitUntil(v) => {
            // I8, by the counter.
            ensure!(
                ctx,
                m.timeline().waits() == prev_waits + 1 && completed >= v,
                "I8: wait_until({v}) returned at {completed}"
            );
        }
        _ => {}
    }

    if let Err(v) = m.check() {
        panic!("{ctx}: the model's own check: I{} {}", v.invariant, v.what);
    }
}

/// One run of 200 operations from `seed`.
fn run(seed: u64, mix: Mix, stats: &mut Stats) {
    let mut rng = Rng(seed);
    let mut m = Model::new();
    let mut sh = Shadow::default();
    let mut vals = vec![TimelineValue::ZERO];
    for step in 0..200 {
        let op = pick_op(&mut rng, mix, &sh);
        let ctx = Ctx { seed, step, op };
        let (prev_completed, prev_waits) = (m.completed().get(), m.timeline().waits());
        sh.begin();
        sh.stats.ops += 1;
        match op {
            Op::Queue(size) => {
                let r = m.queue(size);
                let want = sh.queue(size);
                ensure!(
                    ctx,
                    r == RasterId(want as u32),
                    "queued as {r:?}, shadow {want}"
                );
            }
            Op::Render { in_place, grow } => {
                let v = m.render(in_place, grow).get();
                let want = sh.render(in_place, grow);
                ensure!(ctx, v == want, "render's value {v}, shadow {want}");
            }
            Op::Flush { grow } => {
                let v = m.flush(grow).map(|v| v.get());
                let want = sh.flush(grow);
                ensure!(ctx, v == want, "flush's value {v:?}, shadow {want:?}");
            }
            Op::Release(r) => {
                let id = RasterId(r as u32);
                sh.stats.releases_tried += 1;
                let issued = m.issued();
                let got = m.release(id);
                let want = sh.release(r);
                if want.is_none() {
                    sh.stats.unknown_raster += 1;
                }
                ensure!(
                    ctx,
                    got.is_ok() == want.is_some(),
                    "release returned {got:?}, shadow {want:?}"
                );
                if let Err(e) = got {
                    ensure!(
                        ctx,
                        e == Error::UnknownRaster {
                            raster: id,
                            instance: None
                        },
                        "release's error {e:?}"
                    );
                }
                ensure!(ctx, sh.waits.is_empty(), "shadow: a release waited");
                // No release commits: a queued fill's is a drop (Q1 (b)).
                ensure!(
                    ctx,
                    m.issued() == issued,
                    "a release committed: issued {:?} after {issued:?}",
                    m.issued()
                );
            }
            Op::RasterValue(r) => {
                let got = m.raster_value(RasterId(r as u32)).ok();
                let want = sh.raster_value(r);
                if want.is_some() {
                    sh.stats.raster_values += 1;
                } else {
                    sh.stats.unknown_raster += 1;
                }
                ensure!(ctx, got == want, "raster_value {got:?}, shadow {want:?}");
            }
            Op::WaitUntil(v) => {
                m.wait_until(vals[v as usize]);
                sh.wait(v);
            }
            Op::Poll => {
                let c = m.poll().get();
                ensure!(ctx, c == sh.poll(), "poll {c}, shadow {}", sh.seen);
            }
            Op::Finish(v) => {
                ensure!(ctx, m.finish(vals[v as usize]) == Ok(()), "finish refused");
                sh.finish(v);
            }
            Op::FinishRefused(v) => {
                let value = if v > sh.issued {
                    vals[sh.issued as usize].next()
                } else {
                    vals[v as usize]
                };
                let want = if v > sh.issued {
                    QueueError::NotCommitted
                } else {
                    QueueError::Finished
                };
                ensure!(
                    ctx,
                    m.finish(value) == Err(want),
                    "finish of {v} not refused"
                );
                sh.stats.refused_finishes += 1;
            }
        }
        while vals.len() as u64 <= m.issued().get() {
            vals.push(vals.last().unwrap().next());
        }
        compare(&ctx, &m, &sh, prev_completed, prev_waits);
    }
    let s = &sh.stats;
    let t = stats;
    t.ops += s.ops;
    t.releases_tried += s.releases_tried;
    t.releases_of_queued += s.releases_of_queued;
    t.drops_leaving_a_queue += s.drops_leaving_a_queue;
    t.drops_in_flight += s.drops_in_flight;
    t.pending_recorded += s.pending_recorded;
    t.pending_folded += s.pending_folded;
    t.compactions += s.compactions;
    t.compactions_after_wait += s.compactions_after_wait;
    t.cancelled_compactions += s.cancelled_compactions;
    t.settled_at_compaction += s.settled_at_compaction;
    t.waits_for_pending_alone += s.waits_for_pending_alone;
    t.both_sets_busy += s.both_sets_busy;
    t.set1_chosen += s.set1_chosen;
    t.grows += s.grows;
    t.raster_values += s.raster_values;
    t.unknown_raster += s.unknown_raster;
    t.refused_finishes += s.refused_finishes;
    t.blocking_waits += s.blocking_waits;
    t.out_of_order_finishes += s.out_of_order_finishes;
}

/// 10,000 runs of `mix`; a model panic is reported with its seed.
fn runs(name: &str, base: u64, mix: Mix) -> Stats {
    let mut stats = Stats::default();
    for seed in base..base + 10_000 {
        let r = catch_unwind(AssertUnwindSafe(|| run(seed, mix, &mut stats)));
        if let Err(e) = r {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            panic!("{name}: seed {seed}: {msg}");
        }
    }
    println!("{name}: {stats:?}");
    // Not vacuous: each state and choice the design names was reached.
    assert!(
        stats.compactions > 0 && stats.compactions_after_wait > 0,
        "{name}: {stats:?}"
    );
    assert!(
        stats.both_sets_busy > 0 && stats.set1_chosen > 0,
        "{name}: {stats:?}"
    );
    assert!(
        stats.pending_recorded > 0 && stats.pending_folded > 0,
        "{name}: {stats:?}"
    );
    assert!(
        stats.grows > 0 && stats.releases_of_queued > 0,
        "{name}: {stats:?}"
    );
    assert!(
        stats.out_of_order_finishes > 0 && stats.unknown_raster > 0,
        "{name}: {stats:?}"
    );
    // The rules new at tl4 were reached: drops, also with the queue left
    // non-empty and while a value was in flight, and pending releases
    // settled at a compaction.
    assert!(
        stats.drops_leaving_a_queue > 0 && stats.drops_in_flight > 0,
        "{name}: {stats:?}"
    );
    assert!(stats.settled_at_compaction > 0, "{name}: {stats:?}");
    stats
}

/// Seeded runs, the balanced mix: every operation, completions in any
/// order. Mutations caught: completed past a gap; a fold before
/// ready-at; a busy staging set; `release` waiting; LIFO reuse made FIFO;
/// compaction not waiting for unlearned rasters; `reclaim` not waiting;
/// learning without the layout value (see the reply of tl1-t). New at
/// tl4: a queued fill's release committing a flush (the model of tl1
/// does, and fails at the first such release: `issued` moves); a
/// compaction encoded with a release pending (the order of folds and
/// compactions, and the holes).
#[test]
fn seeded_runs_balanced() {
    runs("balanced", 0x7100_0000, BALANCED);
}

/// Seeded runs, the churn mix: rasters released while their frames run,
/// so releases pend and fold late, compactions wait, and some wait for
/// a pending release alone. Mutations as [`seeded_runs_balanced`].
#[test]
fn seeded_runs_churn() {
    let stats = runs("churn", 0x7200_0000, CHURN);
    assert!(stats.waits_for_pending_alone > 0, "churn: {stats:?}");
}

// ---- By hand ----

fn waits_of(m: &Model) -> Vec<u64> {
    m.events()
        .iter()
        .filter_map(|e| match e {
            Event::Wait { value, .. } => Some(value.get()),
            _ => None,
        })
        .collect()
}

/// The counter: values 1, 2, 3, 4 at commit; completed stops at the
/// first gap whatever finished after it; a wait blocks on each value up
/// to its own, oldest first, then polls past it.
#[test]
fn counter_issues_completes_and_skips_no_gap() {
    let mut t = Timeline::new(ScriptedQueue::new());
    assert_eq!((t.issued(), t.completed()), (tv(0), tv(0)));
    for n in 1..=4 {
        let ticket = t.source_mut().ticket();
        assert_eq!(t.commit(ticket), tv(n));
    }
    assert_eq!(t.issued(), tv(4));
    t.source_mut().finish(2).unwrap();
    t.source_mut().finish(4).unwrap();
    assert_eq!(t.poll(), tv(0), "1 runs: 2 and 4 are behind a gap");
    t.source_mut().finish(1).unwrap();
    assert_eq!(t.poll(), tv(2), "3 runs: 4 is behind a gap");
    assert_eq!(t.in_flight().map(|v| v.get()).collect::<Vec<_>>(), [3, 4]);
    assert!(t.wait_until(tv(3)), "3 was running");
    assert_eq!(t.completed(), tv(4), "the poll after the wait sees 4");
    assert_eq!(t.source().waited(), [3]);
    assert!(!t.wait_until(tv(0)));
    assert!(!t.wait_until(tv(4)));
    assert_eq!((t.waits(), t.blocking_waits()), (3, 1));
    assert_eq!(t.in_flight().count(), 0);
}

/// A value above issued would never complete (design/014, "wait_until").
#[test]
#[should_panic(expected = "internal error: waiting for value 1 above issued 0")]
fn wait_above_issued_panics() {
    Model::new().wait_until(tv(1));
}

/// A raster's ready-at: `None` while queued; the render's value once
/// flushed into it; unchanged by completion; its own flush's value when
/// `flush()` commits it, after which both are learned.
#[test]
fn ready_at_through_queue_flush_and_completion() {
    let mut m = Model::new();
    let r = m.queue(7);
    assert_eq!(m.ready_at(r), Ok(None));
    assert_eq!(m.render(true, false), tv(1));
    assert_eq!(m.ready_at(r), Ok(Some(tv(1))));
    assert_eq!(
        m.slots()[0],
        SlotState::Held {
            size: 7,
            ready_at: tv(1),
            learned: false
        }
    );
    m.finish(tv(1)).unwrap();
    assert_eq!(m.completed(), tv(0), "a completion is seen by a poll");
    assert_eq!(m.poll(), tv(1));
    assert_eq!(m.ready_at(r), Ok(Some(tv(1))));
    let s = m.queue(3);
    assert_eq!(m.ready_at(s), Ok(None));
    assert_eq!(m.flush(false), Some(tv(2)));
    assert_eq!(waits_of(&m), [2]);
    assert_eq!(m.ready_at(s), Ok(Some(tv(2))));
    assert_eq!((m.completed(), m.live()), (tv(2), 10));
    assert_eq!(m.staging(), [Some(tv(2)), None], "set 0 free again at 1");
    assert_eq!(m.raster_value(r), Ok(7));
    assert_eq!(m.raster_value(s), Ok(3));
    m.check().unwrap();
}

/// A held, learned raster folds at its release: free list, holes, live,
/// a compaction due (holes 5 > live 3); no wait; the id unknown after.
#[test]
fn release_of_a_held_learned_raster_folds_at_once() {
    let mut m = Model::new();
    let a = m.queue(5);
    m.queue(3);
    assert_eq!(m.flush(false), Some(tv(1)));
    assert_eq!(m.live(), 8);
    let waits = m.timeline().waits();
    m.release(a).unwrap();
    m.check().unwrap();
    assert_eq!(m.timeline().waits(), waits);
    assert_eq!(m.slots()[0], SlotState::Free);
    assert_eq!(m.free_list(), [0]);
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (5, 3, true));
    assert!(m.pending().is_empty());
    assert!(m.events().contains(&Event::Fold { slot: 0, size: 5 }));
    let unknown = Err(Error::UnknownRaster {
        raster: a,
        instance: None,
    });
    assert_eq!(m.release(a), unknown);
    assert_eq!(m.ready_at(a).map(|_| ()), unknown);
    assert_eq!(m.raster_value(a).map(|_| ()), unknown);
}

/// A held raster not learned is recorded pending (bound: issued at the
/// release); a fold point before its value completes keeps it, a poll is
/// no fold point, and the next fold point after the completion folds it.
#[test]
fn release_of_a_held_unlearned_raster_is_pending_then_folds() {
    let mut m = Model::new();
    let a = m.queue(6);
    let b = m.queue(2);
    assert_eq!(m.render(true, false), tv(1));
    m.release(a).unwrap();
    m.check().unwrap();
    assert_eq!(
        m.pending(),
        [PendingRelease {
            slot: 0,
            ready_at: tv(1),
            bound: tv(1)
        }]
    );
    assert_eq!(
        m.slots()[0],
        SlotState::Pending {
            size: 6,
            ready_at: tv(1),
            learned: false
        }
    );
    m.release(b).unwrap();
    assert_eq!(m.pending().len(), 2);
    let c = m.queue(4);
    assert_eq!(m.slot_of(c), Ok(2), "nothing folded yet: a new slot");
    assert_eq!(m.render(true, false), tv(2));
    m.finish(tv(1)).unwrap();
    assert_eq!(m.poll(), tv(1));
    assert_eq!(m.pending().len(), 2, "a poll is not a fold point");
    assert_eq!(m.free_list(), [] as [u32; 0]);
    m.release(c).unwrap();
    m.check().unwrap();
    assert_eq!(m.free_list(), [0, 1]);
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (8, 0, true));
    assert_eq!(
        m.pending(),
        [PendingRelease {
            slot: 2,
            ready_at: tv(2),
            bound: tv(2)
        }]
    );
    assert_eq!(
        m.timeline().waits(),
        0,
        "no release, no in-place render waited"
    );
}

/// The free list gives the last folded slot first, then new slots.
#[test]
fn free_list_reuses_the_last_folded_first() {
    let mut m = Model::new();
    let ids: Vec<RasterId> = (1..=4).map(|s| m.queue(s)).collect();
    m.flush(false);
    m.release(ids[1]).unwrap();
    m.release(ids[3]).unwrap();
    m.release(ids[0]).unwrap();
    assert_eq!(m.free_list(), [1, 3, 0]);
    assert_eq!((m.holes(), m.live()), (7, 3));
    let slots: Vec<u32> = (0..4)
        .map(|_| {
            let r = m.queue(1);
            m.slot_of(r).unwrap()
        })
        .collect();
    assert_eq!(slots, [0, 3, 1, 4]);
    assert_eq!(m.free_list(), [] as [u32; 0]);
    m.check().unwrap();
}

/// Q3 (a): set 0 first; set 1 when 0 is busy; both busy (2 finished but
/// behind 1's gap), one blocking wait for the older, set 0; both free,
/// set 0 by index.
#[test]
fn staging_takes_the_first_free_set_and_waits_for_the_older() {
    let mut m = Model::new();
    m.queue(1);
    assert_eq!(m.render(true, false), tv(1));
    m.queue(1);
    assert_eq!(m.render(true, false), tv(2));
    assert_eq!(m.staging(), [Some(tv(1)), Some(tv(2))]);
    assert_eq!(m.staging_grown(), [true, true]);
    assert_eq!(m.timeline().blocking_waits(), 0);
    m.finish(tv(2)).unwrap();
    m.queue(1);
    assert_eq!(m.flush(false), Some(tv(3)));
    let choice = m
        .events()
        .iter()
        .find(|e| matches!(e, Event::SetChoice { .. }))
        .cloned();
    assert_eq!(
        choice,
        Some(Event::SetChoice {
            busy: [Some(tv(1)), Some(tv(2))],
            completed: tv(0),
            chosen: 0,
            blocking_waits: 1
        })
    );
    assert_eq!(waits_of(&m), [1, 3]);
    assert_eq!(m.timeline().source().waited(), [1, 3]);
    assert_eq!(m.staging(), [Some(tv(3)), Some(tv(2))]);
    m.check().unwrap();
    m.queue(1);
    assert_eq!(m.render(true, false), tv(4));
    let choice = m
        .events()
        .iter()
        .find(|e| matches!(e, Event::SetChoice { .. }))
        .cloned();
    assert_eq!(
        choice,
        Some(Event::SetChoice {
            busy: [Some(tv(3)), Some(tv(2))],
            completed: tv(3),
            chosen: 0,
            blocking_waits: 0
        })
    );
    assert_eq!(m.staging(), [Some(tv(4)), Some(tv(2))]);
    m.check().unwrap();
}

/// Q2 (a): a compaction due while a held raster is unlearned waits for
/// its writer (2), learns it, compacts at 3 (the layout value), and
/// `flush()` then waits for 3.
#[test]
fn compaction_waits_for_unlearned_held_rasters() {
    let mut m = Model::new();
    let a = m.queue(10);
    m.queue(2);
    assert_eq!(m.flush(false), Some(tv(1)));
    let c = m.queue(1);
    assert_eq!(m.render(true, false), tv(2));
    m.release(a).unwrap();
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (10, 2, true));
    assert_eq!(m.ready_at(c), Ok(Some(tv(2))));
    assert_eq!(m.flush(false), Some(tv(3)));
    m.check().unwrap();
    let kinds: Vec<&str> = m
        .events()
        .iter()
        .filter_map(|e| match e {
            Event::Wait { .. } => Some("wait"),
            Event::Read {
                what: PoolRead::Header(2),
                ..
            } => Some("learn c"),
            Event::Compaction { .. } => Some("compaction"),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, ["wait", "learn c", "compaction", "wait"]);
    assert_eq!(waits_of(&m), [2, 3]);
    assert!(
        m.events()
            .contains(&Event::Compaction { unlearned_held: 0 })
    );
    assert_eq!(m.compactions(), 1);
    assert_eq!(m.layout_at(), tv(3));
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (0, 3, false));
    assert_eq!(m.timeline().blocking_waits(), 3);
}

fn panic_text(f: impl FnOnce()) -> String {
    let e = catch_unwind(AssertUnwindSafe(f)).expect_err("expected a panic");
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// Q4 (a): a failed command buffer panics where first observed: not
/// while an earlier one runs; a poll with `keep_flush`'s text, a wait
/// with `wait_each`'s, each with the error's.
#[test]
fn a_failed_command_buffer_panics_where_first_seen() {
    let mut m = Model::new();
    m.queue(1);
    let a = m.render(true, false);
    m.queue(1);
    let b = m.render(true, false);
    m.fail(b, "boom").unwrap();
    assert_eq!(m.fail(b, "again"), Err(QueueError::Finished));
    assert_eq!(m.poll(), tv(0), "1 runs: 2's failure not reached");
    let mut waiter = m.clone();
    assert_eq!(
        panic_text(|| {
            waiter.wait_until(b);
        }),
        "internal error: a render's command buffer did not complete: boom"
    );
    m.finish(a).unwrap();
    assert_eq!(
        panic_text(|| {
            m.poll();
        }),
        "internal error: a flush's or a joined render's command buffer did not complete: boom"
    );
}

/// The kinds of `m`'s last operation's events that order a settling:
/// waits, header reads, folds and compactions.
fn settling(m: &Model) -> Vec<String> {
    m.events()
        .iter()
        .filter_map(|e| match e {
            Event::Wait { value, .. } => Some(format!("wait {}", value.get())),
            Event::Read {
                what: PoolRead::Header(slot),
                ..
            } => Some(format!("learn {slot}")),
            Event::Fold { slot, size } => Some(format!("fold {slot} of {size}")),
            Event::Compaction { .. } => Some("compaction".to_string()),
            _ => None,
        })
        .collect()
}

/// Whether `m`'s last operation committed, waited, chose a set, folded
/// or compacted.
fn did_any_work(m: &Model) -> bool {
    m.events().iter().any(|e| {
        matches!(
            e,
            Event::Wait { .. }
                | Event::SetChoice { .. }
                | Event::Fold { .. }
                | Event::Compaction { .. }
                | Event::Write { .. }
        )
    })
}

/// Q1 (b), D-71: a queued fill's release drops it. Nothing is committed
/// and nothing waits; the queue is one shorter, the other fills still
/// queued (`ready_at` `None`); its slot is free without a fold (holes
/// stay 0) and is the next fill's; the id is unknown.
///
/// Mutation checked: a queued fill's release committing a flush (the
/// model of tl1's rule) fails it (`issued` 1).
#[test]
fn release_of_a_queued_fill_drops_it() {
    let mut m = Model::new();
    let a = m.queue(5);
    let b = m.queue(3);
    let c = m.queue(2);
    m.release(b).unwrap();
    m.check().unwrap();
    assert_eq!(m.issued(), tv(0), "nothing committed");
    assert_eq!(m.timeline().waits(), 0, "no Tally wait");
    assert!(!did_any_work(&m), "events {:?}", m.events());
    assert!(m.events().contains(&Event::Release {
        tally: 0,
        blocking_waits: 0
    }));
    assert_eq!(m.queued_fills(), 2);
    assert_eq!(m.slots()[1], SlotState::Free);
    assert_eq!(m.free_list(), [1]);
    assert!(m.pending().is_empty());
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (0, 0, false));
    assert_eq!((m.ready_at(a), m.ready_at(c)), (Ok(None), Ok(None)));
    let unknown = Err(Error::UnknownRaster {
        raster: b,
        instance: None,
    });
    assert_eq!(m.release(b), unknown);
    assert_eq!(m.ready_at(b).map(|_| ()), unknown);
    let d = m.queue(4);
    assert_eq!(m.slot_of(d), Ok(1), "the dropped slot is the next fill's");
    assert_eq!(m.flush(false), Some(tv(1)));
    m.check().unwrap();
    assert_eq!((m.live(), m.holes()), (11, 0));
    assert_eq!(m.raster_value(d), Ok(4));
    assert_eq!(m.raster_value(a), Ok(5));
}

/// The tl1 case `gap1_release_whose_flush_waits_for_a_set_panics`,
/// restated: both staging sets busy, a queued fill's release is a drop,
/// with no wait, no set chosen and no command buffer; the other queued
/// fill's flush then waits for the older set as any flush does.
///
/// Mutation checked: a queued fill's release committing a flush (the
/// model of tl1 panics: its flush would wait).
#[test]
fn release_of_a_queued_fill_with_both_sets_busy_drops_it() {
    let mut m = Model::new();
    m.queue(1);
    m.render(true, false);
    m.queue(1);
    m.render(true, false);
    assert_eq!(m.staging(), [Some(tv(1)), Some(tv(2))]);
    let r = m.queue(1);
    let s = m.queue(2);
    assert_eq!(m.slot_of(r), Ok(2));
    m.release(r).unwrap();
    m.check().unwrap();
    assert_eq!(m.issued(), tv(2), "nothing committed");
    assert_eq!(
        (m.timeline().waits(), m.timeline().blocking_waits()),
        (0, 0)
    );
    assert!(!did_any_work(&m), "events {:?}", m.events());
    assert_eq!(m.staging(), [Some(tv(1)), Some(tv(2))], "no set taken");
    assert_eq!(m.queued_fills(), 1);
    assert_eq!(m.free_list(), [2]);
    assert_eq!(m.ready_at(s), Ok(None));
    let t = m.queue(1);
    assert_eq!(m.slot_of(t), Ok(2), "the dropped slot is the next fill's");
    assert_eq!(m.flush(false), Some(tv(3)));
    m.check().unwrap();
    assert_eq!(waits_of(&m), [1, 3], "the flush waits for the older set");
    assert_eq!((m.raster_value(s), m.raster_value(t)), (Ok(2), Ok(1)));
}

/// The tl1 case `gap1_release_whose_flush_waits_for_a_compaction_panics`,
/// restated: a compaction due while a held raster is unlearned; a queued
/// fill's release drops it without encoding the compaction or waiting;
/// the next flush compacts, waiting for the unlearned raster's writer
/// (Q2 (a)).
///
/// Mutation checked: a queued fill's release committing a flush (the
/// model of tl1 panics: its flush would wait for Q2's compaction).
#[test]
fn release_of_a_queued_fill_with_a_compaction_due_drops_it() {
    let mut m = Model::new();
    let a = m.queue(10);
    m.queue(1);
    m.flush(false);
    let c = m.queue(1);
    m.render(true, false);
    let waits_before = (m.timeline().waits(), m.timeline().blocking_waits());
    m.release(a).unwrap();
    assert!(m.compact_pending());
    assert_eq!(m.staging()[1], None, "set 1 is free: a wait would be Q2's");
    let r = m.queue(1);
    let other = m.queue(1);
    assert_eq!(m.slot_of(r), Ok(0), "a's folded slot");
    m.release(r).unwrap();
    m.check().unwrap();
    assert_eq!(m.issued(), tv(2), "nothing committed");
    assert_eq!(
        (m.timeline().waits(), m.timeline().blocking_waits()),
        waits_before,
        "neither release waits"
    );
    assert!(!did_any_work(&m), "events {:?}", m.events());
    assert_eq!((m.compactions(), m.compact_pending()), (0, true));
    assert_eq!(m.queued_fills(), 1);
    assert_eq!(m.free_list(), [0]);
    assert_eq!(m.holes(), 10, "a drop adds nothing to the holes");
    assert_eq!(m.flush(false), Some(tv(3)));
    m.check().unwrap();
    assert_eq!(waits_of(&m), [2, 3]);
    assert_eq!(m.compactions(), 1);
    assert_eq!(m.layout_at(), tv(3));
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (0, 3, false));
    assert_eq!((m.raster_value(c), m.raster_value(other)), (Ok(1), Ok(1)));
}

/// The tl1 case `gap2_a_release_pending_across_a_compaction`, with the
/// design's answer (D-72's amendment, "Pending releases at a
/// compaction"): d, released unlearned, is pending when a's fold makes a
/// compaction due; the compacting flush waits until d's writer (2),
/// learns d, folds it and only then compacts (at 3, the layout value),
/// so the holes are 0 afterwards and nothing folds after the compaction.
///
/// Mutation checked: a compaction encoded with a release pending (the
/// model of tl1 compacts at once and folds d after the compaction,
/// leaving holes 2).
#[test]
fn a_release_pending_at_a_compaction_folds_before_it() {
    let mut m = Model::new();
    let a = m.queue(10);
    m.queue(1);
    m.queue(1);
    m.flush(false);
    let d = m.queue(2);
    assert_eq!(m.render(true, false), tv(2));
    m.release(d).unwrap();
    m.release(a).unwrap();
    assert_eq!(
        m.slots()[3],
        SlotState::Pending {
            size: 2,
            ready_at: tv(2),
            learned: false
        }
    );
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (10, 2, true));
    assert_eq!(m.flush(false), Some(tv(3)));
    m.check().unwrap();
    assert_eq!(
        settling(&m),
        ["wait 2", "learn 3", "fold 3 of 2", "compaction", "wait 3"]
    );
    assert!(
        m.events()
            .contains(&Event::Compaction { unlearned_held: 0 })
    );
    assert_eq!(m.slots()[3], SlotState::Free);
    assert!(m.pending().is_empty());
    assert_eq!(m.free_list(), [0, 3]);
    assert_eq!((m.compactions(), m.layout_at()), (1, tv(3)));
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (0, 2, false));
}

/// A compaction's re-check after the settling: the pending release
/// folded, holes still exceed live, so it compacts; and when the wait
/// for a pending release is the only wait, it is still made (the case
/// the churn runs count as `waits_for_pending_alone`).
#[test]
fn a_compaction_waits_for_a_pending_release_alone() {
    let mut m = Model::new();
    let a = m.queue(10);
    let b = m.queue(4);
    assert_eq!(m.render(true, false), tv(1));
    m.release(b).unwrap();
    assert_eq!(m.pending().len(), 1, "b pending: 1 runs");
    let c = m.queue(3);
    m.finish(tv(1)).unwrap();
    assert_eq!(m.flush(false), Some(tv(2)), "c's flush; a and b learned");
    assert!(m.pending().is_empty(), "b folded by flush()");
    assert_eq!((m.holes(), m.live()), (4, 13));
    let e = m.queue(1);
    assert_eq!(m.slot_of(e), Ok(1), "b's folded slot");
    assert_eq!(m.render(true, false), tv(3));
    m.release(e).unwrap();
    assert_eq!(m.pending().len(), 1, "e pending: 3 runs");
    m.release(a).unwrap();
    assert_eq!((m.holes(), m.live(), m.compact_pending()), (14, 3, true));
    // Every held raster learned: the compaction's one wait is e's.
    assert_eq!(m.flush(false), Some(tv(4)));
    m.check().unwrap();
    assert_eq!(
        settling(&m),
        ["wait 3", "learn 1", "fold 1 of 1", "compaction", "wait 4"]
    );
    assert_eq!((m.holes(), m.live(), m.compactions()), (0, 3, 1));
    assert_eq!(m.raster_value(c), Ok(3));
}

/// `raster_value` waits only until the later of the raster's ready-at
/// and the layout value (design/014, "The inventory", row
/// `raster_value`): a later render in flight that does not grow the pool
/// is not waited for (one wait, for 1, which does not block); one that
/// grows it is (the wait is for 3). Holds for the model of tl1 already.
///
/// Mutations checked (of this test's expectations, made and restored in
/// tl4-t): expecting the wait for the later render (2) in place of 1
/// fails at the first `waits_of`; expecting a wait that ignores the
/// layout value (1) in place of 3 fails at the second.
#[test]
fn raster_value_waits_only_for_its_ready_at_and_the_layout() {
    let mut m = Model::new();
    let a = m.queue(10);
    assert_eq!(m.flush(false), Some(tv(1)));
    m.queue(3);
    assert_eq!(m.render(true, false), tv(2));
    let blocked = m.timeline().blocking_waits();
    assert_eq!(m.raster_value(a), Ok(10));
    m.check().unwrap();
    assert_eq!(waits_of(&m), [1]);
    assert_eq!(m.timeline().blocking_waits(), blocked, "no blocking wait");
    assert_eq!(m.unfinished(), [tv(2)], "the later render still runs");
    m.queue(1);
    assert_eq!(m.render(true, true), tv(3));
    assert_eq!(m.layout_at(), tv(3), "the render grew the pool");
    assert_eq!(m.raster_value(a), Ok(10));
    m.check().unwrap();
    assert_eq!(waits_of(&m), [3]);
    assert!(m.unfinished().is_empty());
}

/// "The second staging set is grown only when used": renders waited for
/// (`render(false, ..)`) and a `flush()`, each completing before the
/// next flush, always find set 0 free and leave set 1 never written; a
/// frame in place not waited for, then fills queued and a second frame
/// in place, takes set 1 with no wait (the testing plan's "queued fills
/// after an unwaited flushing frame make no wait"), and only then is set
/// 1 grown.
#[test]
fn set_1_is_grown_only_when_a_flush_finds_set_0_busy() {
    let mut m = Model::new();
    for n in 1..=3 {
        m.queue(1);
        assert_eq!(m.render(false, false), tv(n));
        m.check().unwrap();
        assert_eq!(m.staging(), [Some(tv(n)), None], "render {n}");
        assert_eq!(m.staging_grown(), [true, false], "render {n}");
    }
    m.queue(1);
    assert_eq!(m.flush(false), Some(tv(4)));
    m.check().unwrap();
    assert_eq!(m.staging(), [Some(tv(4)), None]);
    assert_eq!(m.staging_grown(), [true, false]);
    m.queue(1);
    assert_eq!(m.render(true, false), tv(5));
    m.check().unwrap();
    assert_eq!(m.staging_grown(), [true, false], "set 0 was free at 5");
    let (waits, blocked) = (m.timeline().waits(), m.timeline().blocking_waits());
    m.queue(1);
    assert_eq!(m.render(true, false), tv(6));
    m.check().unwrap();
    assert_eq!(
        (m.timeline().waits(), m.timeline().blocking_waits()),
        (waits, blocked),
        "fills queued after an unwaited flushing frame: no wait"
    );
    assert_eq!(m.staging(), [Some(tv(5)), Some(tv(6))]);
    assert_eq!(m.staging_grown(), [true, true]);
}
