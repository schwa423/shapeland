// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Frame damage history: the buffer-age model (design/001, "Frame damage
//! history").
//!
//! A full-screen render is just a frame whose recorded damage is
//! [`Damage::Full`]; it ages out of the ring like any other entry, so there
//! is no reset special case and no endless full-render loop. Recovery costs
//! exactly one full-target blit on the next frame.

use crate::Damage;

/// Ring buffer of the [`Damage`] rendered in each of the last `K` frames.
///
/// `K` is the maximum number of target images in flight (2 for the A/B
/// scheme, 3 for triple buffering); the ring itself is inline, no heap.
/// Image *ages* are tracked by the image owner (the frameloop, design/002);
/// this type answers the one question ages are for: what to blit forward.
#[derive(Clone, Copy, Debug)]
pub struct DamageHistory<const K: usize> {
    /// `ring[frame % K]` holds the damage rendered in `frame`.
    ring: [Damage; K],
    /// Total frames recorded; the newest entry is `recorded − 1`.
    recorded: u64,
}

impl<const K: usize> DamageHistory<K> {
    /// Creates an empty history: no frames recorded yet.
    pub const fn new() -> Self {
        const { assert!(K > 0, "DamageHistory needs at least one slot") }
        Self {
            ring: [Damage::EMPTY; K],
            recorded: 0,
        }
    }

    /// Records the damage rendered in the frame just produced.
    pub fn record(&mut self, damage: Damage) {
        self.ring[(self.recorded % K as u64) as usize] = damage;
        self.recorded += 1;
    }

    /// The region to blit forward when reusing a target image of the given
    /// age, before rendering the new frame's own damage.
    ///
    /// An image whose content is frame `N − a` has age `a` while frame `N` is
    /// being prepared; its blit-forward region is the union of the last
    /// `a − 1` frames' damage. The union is copied in one pass from the
    /// newest image (age 1), which is already correct for all of those
    /// frames; no chain of intermediate repairs is needed. Age 0 or 1 needs
    /// no blit. The union saturates
    /// to [`Damage::Full`] when the history can't answer: `a > K`, fewer than
    /// `a − 1` frames recorded, or any entry in range is `Full`. An image
    /// with unknown or garbage content should be given age `u32::MAX`.
    pub fn blit_damage(&self, age: u32) -> Damage {
        if age <= 1 {
            return Damage::EMPTY;
        }
        let needed = u64::from(age - 1);
        if age as usize > K || needed > self.recorded {
            return Damage::Full;
        }
        let mut acc = Damage::EMPTY;
        for i in 0..needed {
            acc.union(&self.ring[((self.recorded - 1 - i) % K as u64) as usize]);
        }
        acc
    }
}

impl<const K: usize> Default for DamageHistory<K> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PixelRect;

    fn rects(damage: &Damage) -> &[PixelRect] {
        match damage {
            Damage::Rects(list) => list.as_slice(),
            Damage::Full => panic!("expected Rects, got Full"),
        }
    }

    fn one_rect(x0: i32) -> Damage {
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(x0, 0, x0 + 10, 10));
        d
    }

    #[test]
    fn no_blit_for_fresh_images() {
        let h = DamageHistory::<2>::new();
        assert!(h.blit_damage(0).is_empty());
        assert!(h.blit_damage(1).is_empty());
    }

    #[test]
    fn unknown_content_saturates() {
        let mut h = DamageHistory::<2>::new();
        // Nothing recorded: any real age is unanswerable.
        assert!(h.blit_damage(2).is_full());
        h.record(one_rect(0));
        h.record(one_rect(100));
        // Beyond the ring: garbage/unknown content.
        assert!(h.blit_damage(3).is_full());
        assert!(h.blit_damage(u32::MAX).is_full());
    }

    #[test]
    fn ab_steady_state_blits_previous_frame() {
        let mut h = DamageHistory::<2>::new();
        h.record(one_rect(0)); // frame N−2 (into A)
        h.record(one_rect(100)); // frame N−1 (into B)
        // Preparing frame N into A: age 2 ⇒ blit frame N−1's damage.
        let blit = h.blit_damage(2);
        assert_eq!(rects(&blit), rects(&one_rect(100)));
    }

    #[test]
    fn triple_buffer_unions_two_frames() {
        let mut h = DamageHistory::<3>::new();
        h.record(one_rect(0));
        h.record(one_rect(100));
        h.record(one_rect(200));
        // Age 3 ⇒ union of the last two frames' damage.
        let blit = h.blit_damage(3);
        assert_eq!(rects(&blit).len(), 2);
        let mut expected = one_rect(200);
        expected.union(&one_rect(100));
        assert_eq!(rects(&blit), rects(&expected));
    }

    #[test]
    fn full_render_recovery_worked_example() {
        // The design/001 worked example: frame N is rendered Full into X;
        // frame N+1 (into Y, age 2) blits all of one_ago; frame N+2 (into X)
        // is fully back to incremental.
        let mut h = DamageHistory::<2>::new();
        h.record(one_rect(0)); // steady state before the full render
        h.record(Damage::Full); // frame N
        assert!(h.blit_damage(2).is_full()); // frame N+1: one whole-screen blit
        h.record(one_rect(100)); // frame N+1's own damage
        let blit = h.blit_damage(2); // frame N+2: incremental again
        assert_eq!(rects(&blit), rects(&one_rect(100)));
    }

    #[test]
    fn ring_wraps() {
        let mut h = DamageHistory::<2>::new();
        for i in 0..10 {
            h.record(one_rect(100 * i));
        }
        let blit = h.blit_damage(2);
        assert_eq!(rects(&blit), rects(&one_rect(900)));
    }

    #[test]
    fn full_entry_in_range_saturates_union() {
        let mut h = DamageHistory::<3>::new();
        h.record(Damage::Full);
        h.record(one_rect(0));
        assert!(h.blit_damage(3).is_full()); // union includes the Full entry
        let blit = h.blit_damage(2); // only the newest entry: not Full
        assert_eq!(rects(&blit), rects(&one_rect(0)));
    }
}
