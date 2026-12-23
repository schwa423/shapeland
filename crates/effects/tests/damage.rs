// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Section 5's rule of design/022 against brute force: an image is changed,
//! the whole pipeline (halvings, blur, enlargement) is run in f64 on it, and
//! the pixels that differ are those the rule names, no fewer and no more.
//!
//! The pipeline is written from the design's description of the passes and
//! calls nothing of the crate.

mod common;

use common::{Rng, cells, has, moved, rect};
use shapeland_damage::PixelRect;
use shapeland_effects::{Kernel, TexelRect, grow_damage};

/// An image of f64 over a rect of cells; zero elsewhere.
struct Image {
    over: PixelRect,
    values: Vec<f64>,
}

impl Image {
    fn of(over: PixelRect, value: impl FnMut((i32, i32)) -> f64) -> Self {
        Self {
            over,
            values: cells(over).map(value).collect(),
        }
    }

    fn at(&self, c: (i32, i32)) -> f64 {
        if !has(self.over, c) {
            return 0.0;
        }
        let width = (self.over.x1 - self.over.x0) as usize;
        self.values[(c.1 - self.over.y0) as usize * width + (c.0 - self.over.x0) as usize]
    }

    /// The cells whose values differ from `other`'s.
    fn differing(&self, other: &Self) -> Vec<(i32, i32)> {
        assert_eq!(self.over, other.over);
        cells(self.over)
            .zip(self.values.iter().zip(&other.values))
            .filter(|(_, (a, b))| a != b)
            .map(|(c, _)| c)
            .collect()
    }
}

/// The mean of each 2 × 2 block.
fn halved(i: &Image) -> Image {
    let o = i.over;
    assert!([o.x0, o.y0, o.x1, o.y1].iter().all(|v| v % 2 == 0));
    Image::of(rect(o.x0 / 2, o.y0 / 2, o.x1 / 2, o.y1 / 2), |(x, y)| {
        (i.at((2 * x, 2 * y))
            + i.at((2 * x + 1, 2 * y))
            + i.at((2 * x, 2 * y + 1))
            + i.at((2 * x + 1, 2 * y + 1)))
            / 4.0
    })
}

/// One direction of a Gaussian cut at the reach, whole texels up.
fn blurred(i: &Image, sigma: f64, level: u32, step: (i32, i32)) -> Image {
    let texel = f64::from(1 << level);
    let reach = ((3.0 * sigma).ceil() / texel).ceil() as i32;
    let weights: Vec<f64> = (-reach..=reach)
        .map(|k| (-f64::from(k * k) / (2.0 * (sigma / texel).powi(2))).exp())
        .collect();
    Image::of(i.over, |(x, y)| {
        (-reach..=reach)
            .zip(&weights)
            .map(|(k, w)| w * i.at((x + k * step.0, y + k * step.1)))
            .sum()
    })
}

/// Enlarged by 2^level with linear filtering: a pixel's centre lies between
/// two texel centres on each axis.
fn enlarged(i: &Image, level: u32) -> Image {
    if level == 0 {
        return Image::of(i.over, |c| i.at(c));
    }
    let n = 1 << level;
    let o = i.over;
    let between = |p: i32| {
        let at = (f64::from(p) + 0.5) / f64::from(n) - 0.5;
        (at.floor() as i32, at - at.floor())
    };
    Image::of(rect(o.x0 * n, o.y0 * n, o.x1 * n, o.y1 * n), |(x, y)| {
        let ((tx, fx), (ty, fy)) = (between(x), between(y));
        (1.0 - fy) * ((1.0 - fx) * i.at((tx, ty)) + fx * i.at((tx + 1, ty)))
            + fy * ((1.0 - fx) * i.at((tx, ty + 1)) + fx * i.at((tx + 1, ty + 1)))
    })
}

/// A blur of an image laid out from the effect's origin: its output in
/// texels and what it draws.
fn blur(i: &Image, kernel: &Kernel) -> (Image, Image) {
    let mut small = Image::of(i.over, |c| i.at(c));
    for _ in 0..kernel.level {
        small = halved(&small);
    }
    let one = blurred(&small, kernel.sigma[0], kernel.level, (1, 0));
    let both = blurred(&one, kernel.sigma[1], kernel.level, (0, 1));
    let drawn = enlarged(&both, kernel.level);
    (both, drawn)
}

/// A field of `texels` texels each way around the origin.
fn field(texels: i32, level: u32) -> PixelRect {
    let far = texels << level;
    rect(-far, -far, far, far)
}

/// A sigma for which m is `level`.
fn sigma_at(rng: &mut Rng, level: u32) -> f64 {
    if level == 0 {
        rng.real(0.4, 5.0)
    } else {
        rng.real(2.5, 5.0) * f64::from(1u32 << level)
    }
}

const EVERYWHERE: PixelRect = PixelRect::new(-100_000, -100_000, 100_000, 100_000);

/// Exactly the cells of `expected`, which is not empty.
fn assert_cells(found: &[(i32, i32)], expected: PixelRect, what: &str) {
    assert!(!expected.is_empty(), "{what}: nothing expected");
    assert_eq!(found.len() as u64, expected.area(), "{what}: {expected:?}");
    for &c in found {
        assert!(has(expected, c), "{what}: {c:?} outside {expected:?}");
    }
}

/// One rect of damage, at m = 0 to 5: what differs is exactly the rule's
/// output and landing. The change is a rect raised above zero, so that no
/// difference cancels.
///
/// Mutations: damage grown by the reach in pixels alone; T(d) by division
/// toward zero; no half texel for the filter; a half texel at m = 0; the
/// reach in texels rounded down; the axes exchanged; the origin left out.
#[test]
#[ignore = "e4"]
fn one_rect_changes_exactly_what_the_rule_says() {
    let mut rng = Rng::new(0xe4_05);
    for (level, count) in [(0, 40), (1, 40), (2, 30), (3, 16), (4, 6), (5, 3)] {
        for case in 0..count {
            let kernel = Kernel {
                sigma: [sigma_at(&mut rng, level), sigma_at(&mut rng, level)],
                level,
            };
            // The reach is at most 15 texels; damage lies within 4 of the
            // origin.
            let over = field(if level == 0 { 24 } else { 20 }, level);
            let side = 2 << level;
            let (x, y) = (rng.int(-side, side), rng.int(-side, side));
            let (w, h) = (rng.int(1, side + 1), rng.int(1, side + 1));
            let change = rect(x, y, x + w, y + h);
            let changed = Image::of(over, |c| f64::from(u8::from(has(change, c))));
            let nothing = Image::of(over, |_| 0.0);

            let (one, drawn) = blur(&changed, &kernel);
            let (one_before, drawn_before) = blur(&nothing, &kernel);

            let origin = [rng.int(-300, 300), rng.int(-300, 300)];
            let grown = grow_damage(moved(change, origin), origin, &kernel, EVERYWHERE);
            let what = format!("m {level}, case {case}, {kernel:?}, {change:?}");
            assert_cells(&one.differing(&one_before), grown.output.0, &what);
            let landing = moved(grown.landing, [-origin[0], -origin[1]]);
            assert_cells(&drawn.differing(&drawn_before), landing, &what);
        }
    }
}

/// Random pictures with several rects of new content: nothing differs
/// outside what the rule names for each rect.
///
/// Mutation: the rule applied to the first rect only (in a caller), or any
/// of the growths above made smaller.
#[test]
#[ignore = "e4"]
fn random_pictures_change_nowhere_else() {
    let mut rng = Rng::new(0xe4_06);
    for level in 0..=5 {
        for _ in 0..if level < 4 { 8 } else { 2 } {
            let sigma = sigma_at(&mut rng, level);
            let kernel = Kernel {
                sigma: [sigma; 2],
                level,
            };
            let over = field(24, level);
            let before = Image::of(over, |_| rng.real(0.0, 1.0));
            let near = field(6, level);
            let changes: Vec<PixelRect> = (0..3)
                .map(|_| {
                    let side = 1 + (1 << level);
                    let (x, y) = (rng.int(near.x0, near.x1), rng.int(near.y0, near.y1));
                    rect(x, y, x + rng.int(1, side + 1), y + rng.int(1, side + 1))
                })
                .collect();
            let after = Image::of(over, |c| {
                if changes.iter().any(|r| has(*r, c)) {
                    rng.real(0.0, 1.0)
                } else {
                    before.at(c)
                }
            });
            let grown: Vec<_> = changes
                .iter()
                .map(|r| grow_damage(*r, [0, 0], &kernel, EVERYWHERE))
                .collect();
            let ((one_a, drawn_a), (one_b, drawn_b)) =
                (blur(&before, &kernel), blur(&after, &kernel));
            for c in one_a.differing(&one_b) {
                assert!(grown.iter().any(|g| has(g.output.0, c)), "texel {c:?}");
            }
            for c in drawn_a.differing(&drawn_b) {
                assert!(grown.iter().any(|g| has(g.landing, c)), "pixel {c:?}");
            }
        }
    }
}

/// Nested blurs, each with its own grid and its own clip: the rule once a
/// level, innermost first, against both pipelines run in turn.
///
/// Mutations: the outer rule given the inner damage and not the inner
/// landing; the two applied as one blur of the summed reach; the clip
/// applied before the growth.
#[test]
#[ignore = "e4"]
fn nested_blurs_apply_the_rule_once_a_level() {
    let mut rng = Rng::new(0xe4_07);
    for (outer_level, inner_level) in [(0, 0), (0, 1), (1, 0), (1, 1), (2, 1), (1, 2), (3, 2)] {
        for _ in 0..4 {
            let kernel = |rng: &mut Rng, level| Kernel {
                sigma: [sigma_at(rng, level), sigma_at(rng, level)],
                level,
            };
            let outer = kernel(&mut rng, outer_level);
            let inner = kernel(&mut rng, inner_level);
            // Far enough for both reaches, in whole texels of both grids.
            let coarser = outer_level.max(inner_level);
            let over = field(if coarser == 0 { 68 } else { 44 }, coarser);
            let (x, y) = (rng.int(-6, 6), rng.int(-6, 6));
            let change = rect(x, y, x + rng.int(1, 6), y + rng.int(1, 6));
            let changed = Image::of(over, |c| f64::from(u8::from(has(change, c))));
            let nothing = Image::of(over, |_| 0.0);
            // The inner effect's origin on the outer's grid, and its clip.
            let at = [rng.int(-9, 9), rng.int(-9, 9)];
            let clip = rect(at[0] - 7, at[1] - 40, at[0] + 40, at[1] + 6);

            let both = |i: &Image| {
                let drawn = blur(i, &inner).1;
                let placed = Image::of(over, |c| {
                    if has(clip, c) {
                        drawn.at((c.0 - at[0], c.1 - at[1]))
                    } else {
                        0.0
                    }
                });
                blur(&placed, &outer).1
            };
            let first = grow_damage(moved(change, at), at, &inner, clip);
            assert!(!first.landing.is_empty());
            let second = grow_damage(first.landing, [0, 0], &outer, EVERYWHERE);
            let what = format!("outer {outer:?}, inner {inner:?}, {change:?} at {at:?}");
            assert_cells(
                &both(&changed).differing(&both(&nothing)),
                second.landing,
                &what,
            );
        }
    }
}

/// The design's own number: at sigma 20 a one-pixel change reaches 8 to 15
/// pixels past the reach of 60, by where it lies in its texel.
///
/// Mutation: "d grown by the reach".
#[test]
#[ignore = "e4"]
fn one_pixel_at_sigma_20() {
    let kernel = Kernel {
        sigma: [20.0; 2],
        level: 3,
    };
    for j in 0..8 {
        let pixel = rect(800 + j, 800, 801 + j, 801);
        let grown = grow_damage(pixel, [0, 0], &kernel, EVERYWHERE);
        assert_eq!(grown.output, TexelRect(rect(92, 92, 109, 109)));
        assert_eq!(grown.landing, rect(732, 732, 876, 876));
        let (left, right) = (pixel.x0 - 60 - 732, 876 - (pixel.x1 + 60));
        assert_eq!((left, right), (8 + j, 15 - j));
    }
}

/// The clip cuts the landing and not the output; no damage grows to none.
///
/// Mutations: the clip applied to the output; an empty rect grown.
#[test]
#[ignore = "e4"]
fn clip_and_empty_damage() {
    let kernel = Kernel {
        sigma: [5.0; 2],
        level: 1,
    };
    let change = rect(10, 10, 12, 12);
    let clip = rect(0, 0, 11, 100);
    let cut = grow_damage(change, [0, 0], &kernel, clip);
    let whole = grow_damage(change, [0, 0], &kernel, EVERYWHERE);
    assert_eq!(cut.output, whole.output);
    assert_eq!(cut.landing, whole.landing.intersection(clip));
    let none = grow_damage(PixelRect::EMPTY, [0, 0], &kernel, EVERYWHERE);
    assert!(none.output.0.is_empty() && none.landing.is_empty());
}
