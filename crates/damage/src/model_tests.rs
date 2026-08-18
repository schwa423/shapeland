// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Model-based tests (design/001, "Testing plan"): every operation is
//! mirrored against a naive "set of dirty pixels" bitmask model on a 64×64
//! target. The rect representation must always cover at least the model's
//! pixels (conservativeness); the over-coverage ratio is reported. The
//! generator is hand-rolled (xorshift*), since the crate keeps zero
//! dependencies, dev-dependencies included.

use crate::disjoint::span_mask;
use crate::{Damage, InlineRects, PixelRect};

const N: usize = 64;
const TARGET_BOUNDS: PixelRect = PixelRect::new(0, 0, N as i32, N as i32);

/// The oracle: one bit per pixel of the 64×64 target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pixels {
    rows: [u64; N],
}

impl Pixels {
    const EMPTY: Self = Self { rows: [0; N] };

    fn set(&mut self, rect: PixelRect) {
        let r = rect.clamped_to(TARGET_BOUNDS);
        if r.is_empty() {
            return;
        }
        let mask = span_mask(r.x0 as u32, r.x1 as u32);
        for row in &mut self.rows[r.y0 as usize..r.y1 as usize] {
            *row |= mask;
        }
    }

    /// Like `set`, but panics if any pixel is already set; used to prove
    /// pairwise disjointness while rasterizing.
    fn set_disjoint_checked(&mut self, rect: PixelRect) {
        let r = rect.clamped_to(TARGET_BOUNDS);
        assert_eq!(
            r, rect,
            "disjoint rect {rect:?} strays outside target_bounds"
        );
        if r.is_empty() {
            return;
        }
        let mask = span_mask(r.x0 as u32, r.x1 as u32);
        for row in &mut self.rows[r.y0 as usize..r.y1 as usize] {
            assert_eq!(*row & mask, 0, "rect {rect:?} overlaps a prior rect");
            *row |= mask;
        }
    }

    fn count(&self) -> u64 {
        self.rows
            .iter()
            .map(|row| u64::from(row.count_ones()))
            .sum()
    }

    /// True iff every pixel of `other` is also set in `self`.
    fn covers(&self, other: &Self) -> bool {
        self.rows
            .iter()
            .zip(&other.rows)
            .all(|(mine, theirs)| theirs & !mine == 0)
    }
}

fn rasterize(rects: impl Iterator<Item = PixelRect>) -> Pixels {
    let mut pixels = Pixels::EMPTY;
    for r in rects {
        pixels.set(r);
    }
    pixels
}

/// xorshift64*: tiny, deterministic, good enough for test-case generation.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform-ish in `lo..hi`.
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next() % (hi - lo) as u64) as i32
    }

    /// A random rect straddling the target: coordinates in −8..72, so edge
    /// clamping and fully-outside rects are exercised too.
    fn rect(&mut self) -> PixelRect {
        let x0 = self.range(-8, 72);
        let y0 = self.range(-8, 72);
        let w = self.range(0, 24);
        let h = self.range(0, 24);
        PixelRect::new(x0, y0, x0 + w, y0 + h)
    }
}

/// Accumulates conservative over-coverage across trials and reports it.
struct Coverage {
    name: &'static str,
    extra: u64,
    exact: u64,
    worst: f64,
}

impl Coverage {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            extra: 0,
            exact: 0,
            worst: 1.0,
        }
    }

    fn record(&mut self, got: &Pixels, model: &Pixels) {
        assert!(got.covers(model), "representation lost model pixels");
        self.extra += got.count() - model.count();
        self.exact += model.count();
        if model.count() > 0 {
            self.worst = self.worst.max(got.count() as f64 / model.count() as f64);
        }
    }

    fn report(&self) {
        // Informational, not asserted: coalescing policy is OQ-17 / M5.
        std::eprintln!(
            "{}: over-coverage avg {:.3}×, worst {:.3}×",
            self.name,
            (self.exact + self.extra) as f64 / self.exact.max(1) as f64,
            self.worst,
        );
    }
}

#[test]
fn random_adds_cover_model() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut coverage = Coverage::new("add");
    for _ in 0..200 {
        let mut damage = Damage::EMPTY;
        let mut model = Pixels::EMPTY;
        for _ in 0..40 {
            let r = rng.rect();
            damage.add(r);
            model.set(r);
            if let Damage::Rects(list) = &damage {
                assert!(list.len() <= InlineRects::CAPACITY);
            }
        }
        coverage.record(&rasterize(damage.iter_clamped(TARGET_BOUNDS)), &model);
    }
    coverage.report();
}

#[test]
fn random_unions_cover_model() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let mut coverage = Coverage::new("union");
    for _ in 0..100 {
        let mut a = Damage::EMPTY;
        let mut b = Damage::EMPTY;
        let mut model = Pixels::EMPTY;
        for _ in 0..12 {
            let (ra, rb) = (rng.rect(), rng.rect());
            a.add(ra);
            b.add(rb);
            model.set(ra);
            model.set(rb);
        }
        a.union(&b);
        coverage.record(&rasterize(a.iter_clamped(TARGET_BOUNDS)), &model);
    }
    coverage.report();
}

#[test]
fn disjoint_view_is_disjoint_and_exact_on_fine_grid() {
    // The 64×64 target has 1-pixel tiles, so the tile-granular view must
    // reproduce the stored rects' pixels *exactly*, with no overlap.
    let mut rng = Rng(0x853C_49E6_748F_EA9B);
    for _ in 0..200 {
        let mut damage = Damage::EMPTY;
        for _ in 0..25 {
            damage.add(rng.rect());
        }
        let stored = rasterize(damage.iter_clamped(TARGET_BOUNDS));
        let mut seen = Pixels::EMPTY;
        for r in &damage.disjoint(TARGET_BOUNDS) {
            seen.set_disjoint_checked(r);
        }
        assert_eq!(seen, stored);
    }
}

#[test]
fn disjoint_view_conservative_on_coarse_grid() {
    // A 256×256 target has 4-pixel tiles. Check disjointness and coverage of
    // the stored rects; tile-granular over-coverage is expected.
    let target_bounds = PixelRect::new(0, 0, 256, 256);
    let mut rng = Rng(0xC0FF_EE00_0BAD_F00D);
    for _ in 0..100 {
        let mut damage = Damage::EMPTY;
        for _ in 0..10 {
            let r = rng.rect();
            // Scale up into the larger target.
            damage.add(PixelRect::new(4 * r.x0, 4 * r.y0, 4 * r.x1, 4 * r.y1));
        }
        let mut rects = [PixelRect::EMPTY; 4 * InlineRects::CAPACITY * InlineRects::CAPACITY];
        let mut n = 0;
        for r in &damage.disjoint(target_bounds) {
            assert!(target_bounds.contains(r));
            rects[n] = r;
            n += 1;
        }
        for i in 0..n {
            for j in 0..i {
                assert!(!rects[i].intersects(rects[j]), "rects overlap");
            }
        }
        // Every stored (clamped) rect must be fully covered: its pixels all
        // fall in damaged tiles, and the view emits every damaged tile, so
        // the emitted areas must add up.
        let stored_area = damage.area_within(target_bounds);
        let disjoint_area: u64 = rects[..n].iter().map(|r| r.area()).sum();
        assert!(disjoint_area >= stored_area);
        // And each stored rect's own pixels are inside some union of bands;
        // spot-check by sampling corners.
        for r in damage.iter_clamped(target_bounds) {
            for (x, y) in [(r.x0, r.y0), (r.x1 - 1, r.y1 - 1)] {
                let point = PixelRect::new(x, y, x + 1, y + 1);
                assert!(
                    rects[..n].iter().any(|d| d.contains(point)),
                    "pixel ({x}, {y}) of stored rect {r:?} not covered"
                );
            }
        }
    }
}

#[test]
fn area_within_matches_model_exactly() {
    // area_within is exact (not conservative): it must equal the model's
    // popcount for the *stored* rects.
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    for _ in 0..200 {
        let mut damage = Damage::EMPTY;
        for _ in 0..25 {
            damage.add(rng.rect());
        }
        let stored = rasterize(damage.iter_clamped(TARGET_BOUNDS));
        assert_eq!(damage.area_within(TARGET_BOUNDS), stored.count());
    }
}
