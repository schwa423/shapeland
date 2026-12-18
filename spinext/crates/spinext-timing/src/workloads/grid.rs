// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The paced grid's decisions (design/009, "Terms": calibration probes;
//! D-40), as pure functions of numbers. The paced host calls them with
//! the clock's readings; tests call them with made-up ones.
//!
//! A paced block's time is cut into slots: slot `k` starts at
//! `start + k * period` and ends where slot `k + 1` starts (Mach ticks).
//! Each slot carries at most one action: a timed frame, a cadence probe,
//! or nothing (a skipped slot). The host decides the action of the next
//! slot right after the previous action ends, sleeps to that slot's
//! start, and runs it.
//!
//! # The rule
//!
//! With `every` at least 2, slot `k` is a probe slot when
//! `k % every == every - 1` ([`is_probe_slot`]). [`next_action`] decides
//! the next slot `k` (the first slot not yet decided) from the state and
//! the time `now`:
//!
//! 1. If slot `k` has started (`now` is after its start), it is skipped.
//!    A skipped probe slot owes a probe when the last action was a timed
//!    frame (or there was none yet); at most one probe is owed at a time,
//!    so several skipped probe slots owe one.
//! 2. Else, if `k` is a probe slot: a probe, on time, which also pays an
//!    owed probe; but when the last action was a probe, the slot is
//!    skipped instead and owes nothing, so that two probes never run
//!    back to back.
//! 3. Else, if a probe is owed: the owed probe, deferred, in this slot,
//!    before any timed frame takes it.
//! 4. Else: a timed frame.
//!
//! A probe never shares a slot with a timed frame, and a timed frame never
//! takes a probe slot. The host stops taking slots when its timed frames
//! are done and no probe is owed, so an owed probe runs even after the
//! last timed frame.
//!
//! # What the rule guarantees
//!
//! Let `P` be the probe slots elapsed (those before the first slot not
//! decided, [`probe_slots_in`]), `R` the probes run, and `L` the longest
//! run of consecutive skipped slots. Every elapsed probe slot either ran
//! its probe, or was skipped within a run of skipped slots that a probe
//! ends (rule 3, or rule 2 paying the owed probe) or starts (the probe
//! before it). So each elapsed probe slot lies at most `L` slots from a
//! probe run, a window of `2L + 1` slots holds at most `L + 1` probe
//! slots (`every >= 2`), and `R * (L + 1) >= P`: `R >= ceil(P / (L + 1))`.
//! A block of at least `every` slots elapsed runs at least one probe.
//!
//! # The bound
//!
//! Between two timed frames at most one probe runs (rule 2 forbids a
//! second), and after the last timed frame at most one: a block takes at
//! most `2 * frames + 1` actions, `frames` its fixed number of warm-up and
//! timed frames. Skipped slots take no time of their own; the number of
//! slots is bounded by the time the actions take.

/// A paced block's grid: slot 0 starts at `start`, each slot lasts
/// `period` (both Mach ticks, `period` at least 1), and one slot in every
/// `every` is a probe slot (none when `every` is below 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// Slot 0's start, Mach ticks.
    pub start: u64,
    /// The slot's length, Mach ticks; at least 1.
    pub period: u64,
    /// One slot in every `every` is a probe slot; below 2, none is.
    pub every: u64,
}

impl Grid {
    /// The start of slot `k`: `start + k * period`.
    pub fn slot_start(&self, k: u64) -> u64 {
        self.start + k * self.period
    }
}

/// The slot that time `t` falls in: `(t - start) / period` rounded down,
/// 0 for a time before slot 0's start. A pure function.
///
/// ```
/// use spinext_timing::workloads::grid::{Grid, slot_at};
/// let g = Grid { start: 100, period: 10, every: 30 };
/// assert_eq!((slot_at(&g, 50), slot_at(&g, 100), slot_at(&g, 119), slot_at(&g, 120)), (0, 0, 1, 2));
/// ```
pub fn slot_at(g: &Grid, t: u64) -> u64 {
    t.saturating_sub(g.start) / g.period.max(1)
}

/// Whether slot `k` is a probe slot: `every` at least 2 and
/// `k % every == every - 1` (slots 29, 59, ... at 30). With `every` of 0
/// or 1 no slot is: at 1 every slot would be, leaving none for a frame.
/// A pure function.
///
/// ```
/// use spinext_timing::workloads::grid::is_probe_slot;
/// assert!(is_probe_slot(29, 30) && is_probe_slot(59, 30));
/// assert!(!is_probe_slot(30, 30) && !is_probe_slot(0, 1) && !is_probe_slot(0, 0));
/// ```
pub fn is_probe_slot(k: u64, every: u64) -> bool {
    every >= 2 && k % every == every - 1
}

/// The number of probe slots among slots `0..slots`: `slots / every`, or
/// 0 when `every` is below 2. A pure function.
///
/// ```
/// use spinext_timing::workloads::grid::probe_slots_in;
/// assert_eq!((probe_slots_in(29, 30), probe_slots_in(30, 30), probe_slots_in(90, 30)), (0, 1, 3));
/// ```
pub fn probe_slots_in(slots: u64, every: u64) -> u64 {
    if every >= 2 { slots / every } else { 0 }
}

/// Whether a timed frame in slot `k` that ended at `end` missed its slot:
/// `end` after the slot's end (`slot_start(k + 1)`). A pure function.
///
/// ```
/// use spinext_timing::workloads::grid::{Grid, missed_slot};
/// let g = Grid { start: 0, period: 10, every: 30 };
/// assert!(!missed_slot(&g, 2, 30) && missed_slot(&g, 2, 31));
/// ```
pub fn missed_slot(g: &Grid, k: u64, end: u64) -> bool {
    end > g.slot_start(k + 1)
}

/// The kind of a slot's action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A timed frame (warm-up or timed).
    Frame,
    /// A cadence probe; `deferred` when it is an owed probe run in a slot
    /// that is not a probe slot.
    Probe {
        /// Run late, for a skipped probe slot.
        deferred: bool,
    },
    /// Nothing: the slot is skipped.
    Skip,
}

/// The grid's state between decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridState {
    /// The first slot not yet decided.
    pub next: u64,
    /// Whether the last action taken (not a skip) was a probe; false
    /// before the first.
    pub last_was_probe: bool,
    /// Whether a probe is owed for a skipped probe slot.
    pub owed: bool,
}

impl GridState {
    /// The state before slot 0: nothing taken, nothing owed.
    pub const START: GridState = GridState {
        next: 0,
        last_was_probe: false,
        owed: false,
    };
}

/// The next slot's action, by the rule in this module's docs, given the
/// state and the time `now` (right after the last action ended): returns
/// the slot (`state.next`) and its action. A pure function.
///
/// ```
/// use spinext_timing::workloads::grid::{Action, Grid, GridState, next_action};
/// let g = Grid { start: 0, period: 10, every: 30 };
/// let s = GridState { next: 29, last_was_probe: false, owed: false };
/// assert_eq!(next_action(&g, &s, 285), (29, Action::Probe { deferred: false }));
/// assert_eq!(next_action(&g, &s, 291), (29, Action::Skip));
/// ```
pub fn next_action(g: &Grid, s: &GridState, now: u64) -> (u64, Action) {
    let k = s.next;
    let probe_slot = is_probe_slot(k, g.every);
    let action = if now > g.slot_start(k) || (probe_slot && s.last_was_probe) {
        Action::Skip
    } else if probe_slot {
        Action::Probe { deferred: false }
    } else if s.owed {
        Action::Probe { deferred: true }
    } else {
        Action::Frame
    };
    (k, action)
}

/// The state after slot `k` took `action`: the next slot is `k + 1`; a
/// skipped probe slot after a timed frame (or before any action) owes a
/// probe; a probe pays what is owed. A pure function.
///
/// ```
/// use spinext_timing::workloads::grid::{Action, GridState, after};
/// let s = after(&GridState { next: 29, ..GridState::START }, 29, Action::Skip, 30);
/// assert_eq!((s.next, s.owed), (30, true));
/// ```
pub fn after(s: &GridState, k: u64, action: Action, every: u64) -> GridState {
    match action {
        Action::Skip => GridState {
            next: k + 1,
            last_was_probe: s.last_was_probe,
            owed: s.owed || (is_probe_slot(k, every) && !s.last_was_probe),
        },
        Action::Frame => GridState {
            next: k + 1,
            last_was_probe: false,
            owed: s.owed,
        },
        Action::Probe { .. } => GridState {
            next: k + 1,
            last_was_probe: true,
            owed: false,
        },
    }
}

#[cfg(test)]
mod tests {
    //! Mutations, each run and restored:
    //! - `after` not setting `owed` for a skipped probe slot: caught by
    //!   `skipped_probe_slot_is_owed` and `two_skipped_probe_slots_owe_one`.
    //! - `next_action` taking a slot already started but not ended (a
    //!   frame in the slot a late probe ended in): caught by
    //!   `probe_never_shares_a_slot_with_a_frame`.
    //! - `after` leaving `next` at `k` after a probe: caught by
    //!   `two_skipped_probe_slots_owe_one`.
    //! - `next_action` never running an owed probe: caught by all but
    //!   `missed_slot_and_slot_at`.
    //! - `after` counting owed probes (each skipped probe slot owing one
    //!   more, paid one at a time): caught by `two_skipped_probe_slots_owe_one`.

    use super::*;

    const G: Grid = Grid {
        start: 0,
        period: 10,
        every: 30,
    };

    /// Drives the grid: `frames` timed frames, each lasting `len(i)` ticks
    /// from its slot's start, probes `probe_len` ticks. Returns each
    /// non-skip action with its slot, start and end.
    fn drive(
        frames: usize,
        len: impl Fn(usize) -> u64,
        probe_len: u64,
    ) -> (Vec<(u64, Action, u64, u64)>, GridState) {
        let mut s = GridState::START;
        let mut now = 0;
        let mut done = 0;
        let mut out = Vec::new();
        for _ in 0..100_000 {
            let (k, a) = next_action(&G, &s, now);
            if a == Action::Skip {
                s = after(&s, k, a, G.every);
                continue;
            }
            if done >= frames && !s.owed {
                return (out, s);
            }
            let start = G.slot_start(k).max(now);
            let end = start
                + match a {
                    Action::Frame => {
                        done += 1;
                        len(done - 1)
                    }
                    _ => probe_len,
                };
            out.push((k, a, start, end));
            now = end;
            s = after(&s, k, a, G.every);
        }
        panic!("the grid did not end");
    }

    /// A skipped probe slot is owed: a frame from slot 28 that ends in
    /// slot 30 skips probe slot 29, and the probe runs, deferred, in the
    /// next slot taken (31), before any frame takes it.
    #[test]
    fn skipped_probe_slot_is_owed() {
        let s = GridState {
            next: 29,
            ..GridState::START
        };
        // Slot 28's frame ended at 305, in slot 30.
        let (k, a) = next_action(&G, &s, 305);
        assert_eq!((k, a), (29, Action::Skip));
        let s = after(&s, k, a, G.every);
        assert!(s.owed);
        let (k, a) = next_action(&G, &s, 305);
        assert_eq!((k, a), (30, Action::Skip));
        let s = after(&s, k, a, G.every);
        assert_eq!(
            next_action(&G, &s, 305),
            (31, Action::Probe { deferred: true })
        );
        // Driven: frame 28 (index 28) lasts 25 ticks.
        let (acts, _) = drive(40, |i| if i == 28 { 25 } else { 5 }, 2);
        let probes: Vec<_> = acts
            .iter()
            .filter(|a| matches!(a.1, Action::Probe { .. }))
            .map(|a| (a.0, a.1))
            .collect();
        assert_eq!(probes[0], (31, Action::Probe { deferred: true }));
    }

    /// A probe never shares a slot with a timed frame, and no frame takes a
    /// probe slot, over frames of many lengths (some skipping slots).
    #[test]
    fn probe_never_shares_a_slot_with_a_frame() {
        for seed in 0..50u64 {
            let len = |i: usize| (((i as u64 + 1) * (seed * 7 + 13)) % 47) + 1;
            let (acts, s) = drive(300, len, 3 + seed % 20);
            let mut slots = std::collections::BTreeSet::new();
            for (k, a, start, end) in &acts {
                assert!(slots.insert(*k), "seed {seed}: slot {k} taken twice");
                // Each action starts at its slot's start: nothing else ran
                // in the slot before it.
                assert_eq!(*start, G.slot_start(*k), "seed {seed}: slot {k} shared");
                assert!(end > start);
                if *a == Action::Frame {
                    assert!(!is_probe_slot(*k, G.every), "seed {seed}: frame in {k}");
                }
            }
            for w in acts.windows(2) {
                assert!(w[1].2 >= w[0].3, "seed {seed}: actions overlap");
                assert!(
                    !(matches!(w[0].1, Action::Probe { .. })
                        && matches!(w[1].1, Action::Probe { .. })),
                    "seed {seed}: two probes back to back"
                );
            }
            // The guarantee: R * (L + 1) >= P.
            let taken: std::collections::BTreeSet<u64> = acts.iter().map(|a| a.0).collect();
            let (mut longest, mut run) = (0u64, 0u64);
            for k in 0..s.next {
                if taken.contains(&k) {
                    run = 0;
                } else {
                    run += 1;
                    longest = longest.max(run);
                }
            }
            let r = acts
                .iter()
                .filter(|a| matches!(a.1, Action::Probe { .. }))
                .count() as u64;
            let p = probe_slots_in(s.next, G.every);
            assert!(r * (longest + 1) >= p, "seed {seed}: {r} probes, {p} slots");
            assert!(!s.owed);
        }
    }

    /// Two skipped probe slots owe one probe: a frame from slot 28 that
    /// ends in slot 60 skips probe slots 29 and 59; one deferred probe
    /// runs, then a frame.
    #[test]
    fn two_skipped_probe_slots_owe_one() {
        let mut s = GridState {
            next: 29,
            ..GridState::START
        };
        // Slot 28's frame ended at 605, in slot 60.
        loop {
            let (k, a) = next_action(&G, &s, 605);
            if a != Action::Skip {
                assert_eq!((k, a), (61, Action::Probe { deferred: true }));
                break;
            }
            s = after(&s, k, a, G.every);
        }
        assert!(s.owed);
        let s = after(&s, 61, Action::Probe { deferred: true }, G.every);
        assert!(!s.owed);
        assert_eq!(next_action(&G, &s, 615), (62, Action::Frame));
        let (acts, _) = drive(70, |i| if i == 28 { 325 } else { 5 }, 2);
        let probes = acts
            .iter()
            .filter(|a| matches!(a.1, Action::Probe { .. }))
            .count();
        // Slots 29 and 59 owe one probe (61); slot 89 has its own.
        assert_eq!(probes, 2, "{acts:?}");
    }

    /// The guarantee's base case: a block of at least `every` slots
    /// elapsed runs at least one probe, even when the last frame skips the
    /// only probe slot.
    #[test]
    fn one_probe_in_thirty_slots() {
        let (acts, s) = drive(29, |i| if i == 28 { 15 } else { 5 }, 2);
        assert!(s.next >= 30);
        assert_eq!(acts.last().unwrap().1, Action::Probe { deferred: true });
    }

    #[test]
    fn missed_slot_and_slot_at() {
        let g = Grid {
            start: 1000,
            period: 7,
            every: 30,
        };
        for k in 0..50 {
            let s = g.slot_start(k);
            assert_eq!(slot_at(&g, s), k);
            assert_eq!(slot_at(&g, s + 6), k);
            assert!(!missed_slot(&g, k, s + 7));
            assert!(missed_slot(&g, k, s + 8));
        }
    }
}
