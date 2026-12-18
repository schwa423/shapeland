// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The display-paced cadence's decisions (design/009, "The window"), as
//! pure functions of numbers: the app's render thread calls them with the
//! display link's timestamps; tests call them with made-up ones.
//!
//! A display-paced block runs on [`super::grid`]'s rules with one slot
//! per display update: slot `k` is the update whose target presentation
//! time is `k` display periods after the block's first update's
//! ([`update_slot`]). The display link delivers an update only while the
//! render thread waits in its run loop, so the slots that elapsed while
//! it worked are skipped ([`decide_update`]), as a sleep-paced slot that
//! has started is. An update that arrives after its own `targetTimestamp`
//! (the time by which its frame should be committed) has started late and
//! is skipped too.
//!
//! The display's period is measured from the updates' target
//! presentation times ([`periods`]); a timed frame that ends, its present
//! included, after its update's `targetTimestamp` is a missed frame
//! ([`missed_deadline`]), counted and kept among the samples.
//!
//! All times here are host seconds, the clock of `CACurrentMediaTime`
//! (Mach absolute time in seconds).

use super::grid::{Action, Grid, GridState, after, next_action, probe_slots_in};

/// The largest slot an update may have: about 9.7 hours at 120 Hz, far
/// beyond any block. An update further away is not a slot of the block.
pub const MAX_SLOT: u64 = 1 << 22;

/// The slot of an update whose target presentation time is `target_s`,
/// in a block whose first update's is `first_s`, at `period_s` per slot:
/// `(target_s - first_s) / period_s` rounded to the nearest whole number.
/// `None` when an argument is not finite, `period_s` is not positive, or
/// the slot is below 0 or above [`MAX_SLOT`]. A pure function.
///
/// ```
/// use spinext_timing::workloads::display::update_slot;
/// let p = 1.0 / 120.0;
/// assert_eq!(update_slot(10.0, p, 10.0), Some(0));
/// assert_eq!(update_slot(10.0, p, 10.0 + 3.1 * p), Some(3));
/// assert_eq!(update_slot(10.0, p, 10.0 - p), None);
/// ```
pub fn update_slot(first_s: f64, period_s: f64, target_s: f64) -> Option<u64> {
    if !(first_s.is_finite() && target_s.is_finite() && period_s.is_finite()) || period_s <= 0.0 {
        return None;
    }
    let k = ((target_s - first_s) / period_s).round();
    if !(0.0..=MAX_SLOT as f64).contains(&k) {
        return None;
    }
    Some(k as u64)
}

/// The grid's state after every slot from `state.next` up to `slot`
/// (excluded) was skipped, and how many were: the result of
/// [`super::grid::after`] with [`Action::Skip`] applied to each in turn,
/// computed at once. A skipped probe slot owes a probe unless the last
/// action was a probe. `state` unchanged, 0 skipped, when `slot` is not
/// after `state.next`. A pure function.
///
/// ```
/// use spinext_timing::workloads::display::skip_to;
/// use spinext_timing::workloads::grid::GridState;
/// let (s, n) = skip_to(&GridState { next: 25, ..GridState::START }, 31, 30);
/// assert_eq!((s.next, s.owed, n), (31, true, 6));
/// ```
pub fn skip_to(state: &GridState, slot: u64, every: u64) -> (GridState, u64) {
    if slot <= state.next {
        return (*state, 0);
    }
    let probe_slots = probe_slots_in(slot, every) - probe_slots_in(state.next, every);
    (
        GridState {
            next: slot,
            last_was_probe: state.last_was_probe,
            owed: state.owed || (probe_slots > 0 && !state.last_was_probe),
        },
        slot - state.next,
    )
}

/// What the render thread does with an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateDecision {
    /// Slots skipped before the update's own: those that elapsed while
    /// the render thread worked.
    pub skipped_before: u64,
    /// The update's slot.
    pub slot: u64,
    /// Its action, by [`super::grid::next_action`]: a timed frame, a
    /// probe, or a skip (the update arrived late, or its probe slot
    /// follows a probe).
    pub action: Action,
    /// The grid's state after the action.
    pub state: GridState,
}

/// The decision for an update of slot `slot`, given the grid's state and
/// whether the update arrived after its own `targetTimestamp` (`late`):
/// the slots before it not yet decided are skipped ([`skip_to`]), then
/// [`super::grid::next_action`] decides the update's slot as the paced
/// host would at that slot's start (on time) or after it (late). `None`
/// for an update of a slot already decided (it is ignored). A pure
/// function.
///
/// ```
/// use spinext_timing::workloads::display::decide_update;
/// use spinext_timing::workloads::grid::{Action, GridState};
/// let d = decide_update(30, &GridState { next: 27, ..GridState::START }, 29, false).unwrap();
/// assert_eq!((d.skipped_before, d.action), (2, Action::Probe { deferred: false }));
/// let late = decide_update(30, &GridState { next: 5, ..GridState::START }, 5, true).unwrap();
/// assert_eq!(late.action, Action::Skip);
/// ```
pub fn decide_update(
    every: u64,
    state: &GridState,
    slot: u64,
    late: bool,
) -> Option<UpdateDecision> {
    if slot < state.next {
        return None;
    }
    let (s, skipped_before) = skip_to(state, slot, every);
    // Slot `k` starts at `k` on a grid of one tick per slot: an update on
    // time is decided at its slot's start, a late one after it.
    let g = Grid {
        start: 0,
        period: 1,
        every,
    };
    let now = if late { u64::MAX } else { slot };
    let (k, action) = next_action(&g, &s, now);
    Some(UpdateDecision {
        skipped_before,
        slot: k,
        action,
        state: after(&s, k, action, every),
    })
}

/// The differences between consecutive target presentation times, in
/// the order given: the display's period as delivered, a multiple of it
/// where updates were skipped. Empty for fewer than two times. A pure
/// function.
///
/// ```
/// use spinext_timing::workloads::display::periods;
/// assert_eq!(periods(&[1.0, 1.5, 2.5]), vec![0.5, 1.0]);
/// ```
pub fn periods(presentation_s: &[f64]) -> Vec<f64> {
    presentation_s.windows(2).map(|w| w[1] - w[0]).collect()
}

/// Whether a frame that ended at `end_s` missed its update's
/// `targetTimestamp` `target_s`: it ended after it. A pure function.
///
/// ```
/// use spinext_timing::workloads::display::missed_deadline;
/// assert!(!missed_deadline(1.0, 1.0) && missed_deadline(1.000001, 1.0));
/// ```
pub fn missed_deadline(end_s: f64, target_s: f64) -> bool {
    end_s > target_s
}

/// The first pixel at which `bgra` (a drawable read back, 4 bytes per
/// pixel in memory order blue, green, red, alpha) differs from `rgba`
/// (`cpu`'s pixels, red, green, blue, alpha) with red and blue swapped;
/// `None` when every pixel equals. When the lengths differ, or one is not
/// whole pixels, the first pixel not present in both whole. A pure
/// function.
///
/// ```
/// use spinext_timing::workloads::display::first_swapped_difference;
/// assert_eq!(first_swapped_difference(&[3, 2, 1, 4], &[1, 2, 3, 4]), None);
/// assert_eq!(first_swapped_difference(&[3, 2, 1, 4, 0, 0, 0, 0], &[1, 2, 3, 4, 0, 0, 1, 0]), Some(1));
/// ```
pub fn first_swapped_difference(bgra: &[u8], rgba: &[u8]) -> Option<usize> {
    let whole = bgra.len().min(rgba.len()) / 4;
    let first = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgba.as_chunks::<4>().0)
        .position(|(b, r)| *b != [r[2], r[1], r[0], r[3]]);
    if first.is_some() {
        return first;
    }
    let same = bgra.len() == rgba.len() && bgra.len().is_multiple_of(4);
    (!same).then_some(whole)
}

#[cfg(test)]
mod tests {
    //! Mutations, each run and restored:
    //! - `skip_to` owing a probe after a probe (dropping
    //!   `!state.last_was_probe`): caught by `skip_to_equals_repeated_skips`.
    //! - `skip_to` counting probe slots up to `slot` included
    //!   (`probe_slots_in(slot + 1, ..)`): caught by
    //!   `skip_to_equals_repeated_skips`.
    //! - `decide_update` deciding a late update as on time: caught by
    //!   `late_update_is_skipped_and_owes`.
    //! - `update_slot` truncating instead of rounding: caught by
    //!   `update_slot_rounds_jitter`.
    //! - `first_swapped_difference` comparing without the swap
    //!   (`b != r`): caught by `swapped_difference_finds_each_channel`.
    //! - `first_swapped_difference` ignoring a length difference: caught
    //!   by `swapped_difference_finds_each_channel`.

    use super::*;

    /// [`skip_to`] equals [`after`] with [`Action::Skip`] applied slot by
    /// slot, from every state over a range of slots.
    #[test]
    fn skip_to_equals_repeated_skips() {
        for every in [0u64, 1, 2, 3, 30] {
            for next in 0..70u64 {
                for (last_was_probe, owed) in [(false, false), (true, false), (false, true)] {
                    let start = GridState {
                        next,
                        last_was_probe,
                        owed,
                    };
                    let mut s = start;
                    for slot in next..next + 70 {
                        let (got, n) = skip_to(&start, slot, every);
                        assert_eq!(got, s, "every {every} from {start:?} to {slot}");
                        assert_eq!(n, slot - next);
                        s = after(&s, slot, Action::Skip, every);
                    }
                }
            }
        }
    }

    /// An update that arrives after its `targetTimestamp` is skipped, and
    /// when its slot is a probe slot after a frame it owes a probe, which
    /// the next update on time runs, deferred.
    #[test]
    fn late_update_is_skipped_and_owes() {
        let s = GridState {
            next: 29,
            ..GridState::START
        };
        let d = decide_update(30, &s, 29, true).unwrap();
        assert_eq!((d.skipped_before, d.action), (0, Action::Skip));
        assert!(d.state.owed);
        let d = decide_update(30, &d.state, 30, false).unwrap();
        assert_eq!(d.action, Action::Probe { deferred: true });
        let d = decide_update(30, &d.state, 31, false).unwrap();
        assert_eq!(d.action, Action::Frame);
        // On time, the same slot runs its probe.
        let d = decide_update(30, &s, 29, false).unwrap();
        assert_eq!(d.action, Action::Probe { deferred: false });
        // An update of a slot already decided is ignored.
        assert_eq!(decide_update(30, &d.state, 29, false), None);
    }

    /// Slots from timestamps with jitter of up to 40% of a period either
    /// way round to the nearest slot.
    #[test]
    fn update_slot_rounds_jitter() {
        let p = 1.0 / 120.0;
        for k in 0..500u64 {
            for j in [-0.4, -0.1, 0.0, 0.1, 0.4] {
                let t = 100.0 + (k as f64 + j) * p;
                assert_eq!(update_slot(100.0, p, t), Some(k), "slot {k} jitter {j}");
            }
        }
        assert_eq!(update_slot(100.0, 0.0, 100.0), None);
        assert_eq!(update_slot(100.0, p, f64::NAN), None);
        assert_eq!(update_slot(0.0, 1.0, (MAX_SLOT + 1) as f64), None);
    }

    /// A read-back drawable equal to `cpu`'s pixels with red and blue
    /// swapped gives `None`; a change in any one byte of any pixel, or a
    /// missing pixel, gives that pixel.
    #[test]
    fn swapped_difference_finds_each_channel() {
        let rgba: Vec<u8> = (0..64u32).map(|i| (i * 37 % 251) as u8).collect();
        let bgra: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        assert_eq!(first_swapped_difference(&bgra, &rgba), None);
        for byte in 0..bgra.len() {
            let mut b = bgra.clone();
            b[byte] ^= 1;
            assert_eq!(first_swapped_difference(&b, &rgba), Some(byte / 4));
        }
        assert_eq!(first_swapped_difference(&bgra[..60], &rgba), Some(15));
        assert_eq!(first_swapped_difference(&bgra, &rgba[..61]), Some(15));
    }
}
