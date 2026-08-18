// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The [`Damage`] list type and its fixed-capacity inline storage.

use crate::PixelRect;
use crate::disjoint::DisjointRects;

const INLINE_CAPACITY: usize = 15;

/// A fixed-capacity inline vector of [`PixelRect`]s: `[PixelRect; CAPACITY]`
/// plus a length, `Copy`, never allocating. Hand-rolled rather than a
/// dependency so `Copy` is guaranteed and the dependency tree stays empty
/// (design/001).
#[derive(Clone, Copy, Debug)]
pub struct InlineRects {
    rects: [PixelRect; INLINE_CAPACITY],
    len: u8,
}

impl InlineRects {
    /// Maximum number of rects stored inline.
    pub const CAPACITY: usize = INLINE_CAPACITY;

    /// An empty list.
    pub const EMPTY: Self = Self {
        rects: [PixelRect::EMPTY; INLINE_CAPACITY],
        len: 0,
    };

    /// Number of stored rects.
    pub fn len(&self) -> usize {
        self.len as usize
    }

    /// True iff no rects are stored.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The stored rects.
    pub fn as_slice(&self) -> &[PixelRect] {
        &self.rects[..self.len as usize]
    }

    /// Exact area in pixels of the union of the stored rects, with overlap
    /// counted once. Plane-sweep over compressed x-coordinates; O(CAPACITY²·log)
    /// worst case, no allocation.
    pub fn area(&self) -> u64 {
        union_area(self.as_slice())
    }

    fn push(&mut self, rect: PixelRect) {
        debug_assert!(self.len() < Self::CAPACITY);
        self.rects[self.len as usize] = rect;
        self.len += 1;
    }
}

/// Structural, order-sensitive equality on the stored rects. (Two lists
/// covering the same pixels via different rects compare unequal.)
impl PartialEq for InlineRects {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for InlineRects {}

impl Default for InlineRects {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Owning iterator over an [`InlineRects`] (everything is `Copy`, so the
/// iterator carries the list by value).
#[derive(Clone, Debug)]
pub struct InlineRectsIter {
    list: InlineRects,
    pos: u8,
}

impl Iterator for InlineRectsIter {
    type Item = PixelRect;

    fn next(&mut self) -> Option<PixelRect> {
        if self.pos < self.list.len {
            let rect = self.list.rects[self.pos as usize];
            self.pos += 1;
            Some(rect)
        } else {
            None
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = (self.list.len - self.pos) as usize;
        (n, Some(n))
    }
}

impl ExactSizeIterator for InlineRectsIter {}

impl IntoIterator for InlineRects {
    type Item = PixelRect;
    type IntoIter = InlineRectsIter;

    fn into_iter(self) -> InlineRectsIter {
        InlineRectsIter { list: self, pos: 0 }
    }
}

impl<'a> IntoIterator for &'a InlineRects {
    type Item = &'a PixelRect;
    type IntoIter = core::slice::Iter<'a, PixelRect>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

/// A frame's damage: either a bounded list of rects or the entire target.
///
/// ~256 bytes, `Copy`, passed and stored by value, never allocating.
/// Stored rects may overlap; disjointness is a *view*
/// ([`disjoint`](Self::disjoint)), not an invariant (design/001, "Overlap
/// policy").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// The size asymmetry is the point: boxing the large variant would reintroduce
// exactly the heap allocation this type exists to avoid (design/001).
#[expect(clippy::large_enum_variant)]
pub enum Damage {
    /// Damaged rects; an empty list means nothing is damaged. May overlap.
    Rects(InlineRects),
    /// The entire target is damaged / its contents are unknown.
    Full,
}

const _: () = assert!(core::mem::size_of::<Damage>() <= 256);

impl Damage {
    /// No damage.
    pub const EMPTY: Self = Self::Rects(InlineRects::EMPTY);

    /// True iff nothing is damaged.
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Rects(list) if list.is_empty())
    }

    /// True iff the entire target is damaged.
    pub fn is_full(&self) -> bool {
        matches!(self, Self::Full)
    }

    /// Adds a damaged rect (empty rects are ignored; `Full` absorbs
    /// everything).
    ///
    /// Two forms of coalescing keep the list bounded (v1 policy, OQ-17):
    ///
    /// - **Substantial overlap:** the incoming rect is merged into an
    ///   existing rect when their bounding union covers no more area than the
    ///   two counted separately: the overlap (or exact adjacency) pays for
    ///   the corners the union adds. Mere intersection is *not* enough: a
    ///   thin column crossing a thin row overlaps by one pixel, but their
    ///   union would blanket a huge mostly-undamaged rect, so they stay
    ///   separate. Among qualifying rects the one growing least is chosen.
    ///   This subsumes containment in either direction, and cheaply bounds
    ///   the worst overlap cases on both the blit and render paths.
    ///   Merges don't cascade: the grown rect may newly overlap other stored
    ///   rects, and that overlap simply persists (permitted by the overlap
    ///   policy, and subject to the same merge test on later `add`s).
    /// - **Overflow:** at `InlineRects::CAPACITY` rects, the incoming rect is
    ///   merged into the existing rect whose union grows its area least.
    ///
    /// Collapsing to `Full` when coverage degenerates is *not* done here:
    /// `Damage` doesn't know the target, so that threshold decision belongs
    /// to the caller via [`coverage_of`](Self::coverage_of) (OQ-6).
    pub fn add(&mut self, rect: PixelRect) {
        if rect.is_empty() {
            return;
        }
        let Damage::Rects(list) = self else {
            return;
        };
        let incoming_area = rect.area();
        // One pass tracks two candidates: the best "no-brainer" merge, and
        // the unconditional min-growth rect for the overflow fallback.
        let mut merge: Option<(usize, u64)> = None;
        let mut min_growth = (0, u64::MAX);
        for (i, r) in list.as_slice().iter().enumerate() {
            let union_area = r.union(rect).area();
            // Growth is the pair's exact footprint delta, so minimizing it
            // already credits overlap with the candidate 1:1; no pairwise
            // candidate can beat it. What it ignores is overlap with *other*
            // stored rects. Exact accounting would cost a union-area sweep
            // per candidate (~CAPACITY× per add), a policy variant for
            // OQ-17.
            let growth = union_area - r.area();
            if growth < min_growth.1 {
                min_growth = (i, growth);
            }
            // The sum counts the overlap twice, which is the point: merging
            // is a no-brainer when the bounding box adds no more pixels than
            // the overlap double-counts. (Each area can approach 2^64, so the
            // sum saturates; saturating_add is branchless, almost free.)
            let both_areas_including_overlap = r.area().saturating_add(incoming_area);
            if union_area <= both_areas_including_overlap && merge.is_none_or(|(_, g)| growth < g) {
                merge = Some((i, growth));
            }
        }

        // If a "no-brainer" merge candidate was found, use it.
        // Otherwise, append if not full, min-growth coalesce if full.
        let slot = match merge {
            Some((i, _)) => i,
            None if list.len() < InlineRects::CAPACITY => {
                list.push(rect);
                return;
            }
            None => min_growth.0,
        };
        list.rects[slot] = list.rects[slot].union(rect);
    }

    /// Accumulates `other` into `self`: the multi-frame union used by
    /// [`DamageHistory`](crate::DamageHistory). Saturates to `Full`.
    pub fn union(&mut self, other: &Damage) {
        match other {
            Damage::Full => *self = Damage::Full,
            Damage::Rects(list) => {
                for &rect in list {
                    self.add(rect);
                }
            }
        }
    }

    /// Exact damaged area within `target_bounds`, in pixels (overlap counted once).
    pub fn area_within(&self, target_bounds: PixelRect) -> u64 {
        self.clamped(target_bounds).area()
    }

    /// Fraction of `target_bounds` damaged, in `[0, 1]`, an input for the OQ-6
    /// full-render-vs-blit threshold. An empty target yields 0.
    pub fn coverage_of(&self, target_bounds: PixelRect) -> f32 {
        let target_area = target_bounds.area();
        if target_area == 0 {
            0.0
        } else {
            self.area_within(target_bounds) as f32 / target_area as f32
        }
    }

    /// Iterates the damage clamped to `target_bounds`, empties skipped.
    /// `Full` yields `target_bounds` itself, so consumers need no special case.
    pub fn iter_clamped(&self, target_bounds: PixelRect) -> InlineRectsIter {
        self.clamped(target_bounds).into_iter()
    }

    /// A pairwise-disjoint view of the damage within `target_bounds`, for consumers
    /// that require disjoint rects (vello_hybrid's scissored-render API,
    /// PR #1737). Tile-granular and conservative: covers at least the damaged
    /// pixels. See [`DisjointRects`].
    pub fn disjoint(&self, target_bounds: PixelRect) -> DisjointRects {
        DisjointRects::new(self, target_bounds)
    }

    /// The damage clamped to `target_bounds` as a rect list. Clamping never grows
    /// the rect count, so the result always fits.
    fn clamped(&self, target_bounds: PixelRect) -> InlineRects {
        let mut out = InlineRects::EMPTY;
        match self {
            Damage::Full => {
                if !target_bounds.is_empty() {
                    out.push(target_bounds);
                }
            }
            Damage::Rects(list) => {
                for r in list {
                    let c = r.clamped_to(target_bounds);
                    if !c.is_empty() {
                        out.push(c);
                    }
                }
            }
        }
        out
    }
}

impl Default for Damage {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Exact area of the union of `rects` (overlap counted once), by plane sweep:
/// for each slab between adjacent distinct x-edges, sum the merged y-extent
/// of the rects spanning it. Fixed-size scratch, no allocation.
fn union_area(rects: &[PixelRect]) -> u64 {
    debug_assert!(rects.len() <= INLINE_CAPACITY);
    let mut xs = [0i32; 2 * INLINE_CAPACITY];
    let mut n = 0;
    for r in rects {
        if !r.is_empty() {
            xs[n] = r.x0;
            xs[n + 1] = r.x1;
            n += 2;
        }
    }
    let xs = &mut xs[..n];
    xs.sort_unstable();

    let mut total = 0u64;
    for w in xs.windows(2) {
        let (xa, xb) = (w[0], w[1]);
        if xa == xb {
            continue;
        }
        let slab_width = (xb as i64 - xa as i64) as u64;
        // y-intervals of the rects spanning this slab, merged in sorted order.
        let mut ys = [(0i32, 0i32); INLINE_CAPACITY];
        let mut m = 0;
        for r in rects {
            if !r.is_empty() && r.x0 <= xa && xb <= r.x1 {
                ys[m] = (r.y0, r.y1);
                m += 1;
            }
        }
        let ys = &mut ys[..m];
        ys.sort_unstable();
        let mut covered = 0u64;
        let mut current: Option<(i32, i32)> = None;
        for &(y0, y1) in ys.iter() {
            match current {
                None => current = Some((y0, y1)),
                Some((c0, c1)) if y0 > c1 => {
                    covered += (c1 as i64 - c0 as i64) as u64;
                    current = Some((y0, y1));
                }
                Some((c0, c1)) => current = Some((c0, c1.max(y1))),
            }
        }
        if let Some((c0, c1)) = current {
            covered += (c1 as i64 - c0 as i64) as u64;
        }
        total += covered * slab_width;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_ignores_empty_rects() {
        let mut d = Damage::EMPTY;
        d.add(PixelRect::EMPTY);
        d.add(PixelRect::new(9, 3, 9, 30)); // zero width
        assert!(d.is_empty());
    }

    #[test]
    fn add_merges_contained_rects() {
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(0, 0, 100, 100));
        d.add(PixelRect::new(10, 10, 20, 20)); // inside the first
        d.add(PixelRect::new(-5, -5, 200, 200)); // contains the first
        let Damage::Rects(list) = d else {
            panic!("expected Rects")
        };
        assert_eq!(list.as_slice(), &[PixelRect::new(-5, -5, 200, 200)]);
    }

    #[test]
    fn add_merges_exact_adjacency() {
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(0, 0, 10, 10));
        d.add(PixelRect::new(10, 0, 20, 10)); // shares a full edge
        let Damage::Rects(list) = d else {
            panic!("expected Rects")
        };
        assert_eq!(list.as_slice(), &[PixelRect::new(0, 0, 20, 10)]);
    }

    #[test]
    fn add_keeps_crossing_thin_rects_separate() {
        // Intersection alone must not trigger a merge: a thin column crossing
        // a thin row overlaps by one pixel, but their bounding union
        // (1200×1200 = 1,440,000) dwarfs their summed areas (2400), so the
        // criterion rejects it. Merging here would blanket everything between
        // them, e.g. damage rects sitting in the four quadrants around the
        // crossing point.
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(600, 100, 601, 1300)); // 1-wide column
        d.add(PixelRect::new(100, 600, 1300, 601)); // 1-tall row
        let Damage::Rects(list) = d else {
            panic!("expected Rects")
        };
        assert_eq!(
            list.as_slice(),
            &[
                PixelRect::new(600, 100, 601, 1300),
                PixelRect::new(100, 600, 1300, 601),
            ],
            "crossing thin rects must be stored unmerged"
        );
    }

    #[test]
    fn add_keeps_distant_rects_separate() {
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(0, 0, 10, 10));
        d.add(PixelRect::new(500, 500, 510, 510));
        let Damage::Rects(list) = d else {
            panic!("expected Rects")
        };
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn overflow_coalesces_and_stays_conservative() {
        // Diagonal rects far enough apart that no substantial-overlap merge
        // triggers; twice CAPACITY of them forces overflow coalescing.
        let mut d = Damage::EMPTY;
        let mut originals = [PixelRect::EMPTY; 2 * InlineRects::CAPACITY];
        for (i, slot) in originals.iter_mut().enumerate() {
            let c = 100 * i as i32;
            *slot = PixelRect::new(c, c, c + 10, c + 10);
        }
        for r in originals {
            d.add(r);
        }
        let Damage::Rects(list) = d else {
            panic!("expected Rects")
        };
        assert_eq!(list.len(), InlineRects::CAPACITY);
        // Conservative: every added rect is contained in some stored rect
        // (merging only ever unions, so coverage never shrinks).
        for r in originals {
            assert!(
                list.as_slice().iter().any(|s| s.contains(r)),
                "lost coverage of {r:?}"
            );
        }
    }

    #[test]
    fn union_saturates_to_full() {
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(0, 0, 10, 10));
        d.union(&Damage::Full);
        assert!(d.is_full());
        // Full absorbs further adds.
        d.add(PixelRect::new(50, 50, 60, 60));
        assert!(d.is_full());
    }

    #[test]
    fn union_accumulates_rects() {
        let mut a = Damage::EMPTY;
        a.add(PixelRect::new(0, 0, 10, 10));
        let mut b = Damage::EMPTY;
        b.add(PixelRect::new(500, 0, 510, 10));
        a.union(&b);
        let Damage::Rects(list) = a else {
            panic!("expected Rects")
        };
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn area_counts_overlap_once() {
        // Slight overlap, not enough to trigger the merge criterion:
        // union area 400 > 100 + 121.
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(0, 0, 10, 10));
        d.add(PixelRect::new(9, 9, 20, 20));
        let Damage::Rects(list) = d else {
            panic!("expected Rects")
        };
        assert_eq!(list.len(), 2, "premise: rects stored separately");
        let target_bounds = PixelRect::new(0, 0, 64, 64);
        assert_eq!(d.area_within(target_bounds), 100 + 121 - 1);
    }

    #[test]
    fn iter_clamped_full_yields_target() {
        let target_bounds = PixelRect::new(0, 0, 64, 64);
        let rects: [PixelRect; 1] = [target_bounds];
        assert!(Damage::Full.iter_clamped(target_bounds).eq(rects));
        assert_eq!(Damage::Full.iter_clamped(PixelRect::EMPTY).count(), 0);
    }

    #[test]
    fn iter_clamped_clamps_and_skips() {
        let target_bounds = PixelRect::new(0, 0, 64, 64);
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(-10, -10, 10, 10)); // straddles the edge
        d.add(PixelRect::new(100, 100, 200, 200)); // fully outside
        let got: [Option<PixelRect>; 2] = {
            let mut it = d.iter_clamped(target_bounds);
            [it.next(), it.next()]
        };
        assert_eq!(got, [Some(PixelRect::new(0, 0, 10, 10)), None]);
    }

    #[test]
    fn coverage_bounds() {
        let target_bounds = PixelRect::new(0, 0, 64, 64);
        assert_eq!(Damage::Full.coverage_of(target_bounds), 1.0);
        assert_eq!(Damage::EMPTY.coverage_of(target_bounds), 0.0);
        assert_eq!(Damage::Full.coverage_of(PixelRect::EMPTY), 0.0);
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(0, 0, 32, 64));
        assert_eq!(d.coverage_of(target_bounds), 0.5);
    }
}
