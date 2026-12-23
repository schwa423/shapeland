// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A shadow's coverage image (design/022, section 3a and prediction P3;
//! step e5): what it is a function of, how large it is, and that what is
//! seen of it, through the renderer's enlargement, is a Gaussian blur of
//! the outline to 4 levels of 255, the bound of step e1.

#![cfg(target_os = "macos")]

mod cards_common;

use cards_common::{Outline, cover, frame_of, gaussian, is_within, node, plan};
use shapeland_effects::{Limits, reach, shadow_bounds, working_level};
use spinext_core::{Color, Rect, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_timing::cards::shadow::{Plan, RoundRect, ShadowNode, Shadows, ShapeShadow};

/// The bound, in levels of 255.
const BOUND: f64 = 4.0;

fn shadow(size: [f64; 2], radius: f64, sigma: f64) -> ShapeShadow {
    ShapeShadow {
        caster: RoundRect { size, radius },
        offset: [0.0, 0.0],
        sigma,
        color: Color::new(0, 0, 0, 255),
    }
}

/// P3's size: the image of a 400 × 300 caster at sigma 8 is 224 × 174
/// texels at a whole pixel and never over 39,375 bytes at a fraction; it
/// has as many texels as its bytes say, wherever on or off the surface it
/// is.
///
/// Catches: a texel's margin kept around the image; an image cut to the
/// view; a level by the rule before D-114 (9,944 bytes, or four times too
/// many); a fraction that costs two texels.
#[test]
fn an_image_is_no_larger_than_predicted() {
    let card = shadow([400.0, 300.0], 12.0, 8.0);
    for at in [[0.0, 0.0], [100.0, 90.0], [-300.0, 5000.0]] {
        let p = Plan::new(&card, at, 1.0).unwrap();
        assert_eq!(p.key.level(), 1);
        assert_eq!(p.key.image_size(), [224, 174], "{at:?}");
        assert_eq!(p.bytes(), 38_976);
    }
    for i in 1..32 {
        let f = f64::from(i) / 32.0;
        let p = Plan::new(&card, [70.0 + f, 40.0 + (0.4 + f) % 1.0], 1.0).unwrap();
        assert!(p.bytes() <= 39_375, "{f}: {} bytes", p.bytes());
        assert_eq!(p.key.coverage().len() as u64, p.bytes(), "{f}");
    }
}

/// The level is the effect crate's, at both sides of every boundary, up to
/// the 8 a paint can enlarge by.
///
/// Catches: a level by a logarithm that misses 5, 10 or 20; a level of 9,
/// which every renderer refuses.
#[test]
fn the_level_is_the_working_scales() {
    let level = |sigma: f64| {
        let p = Plan::new(&shadow([30.0, 20.0], 0.0, sigma), [0.0, 0.0], 1.0);
        u32::from(p.unwrap().key.level())
    };
    for sigma in [
        0.5, 1.0, 2.5, 4.999, 5.0, 8.0, 9.999, 10.0, 20.0, 40.0, 1279.0,
    ] {
        assert_eq!(level(sigma), working_level(sigma), "sigma {sigma}");
    }
    assert_eq!(level(3000.0), 8);
}

/// The key keeps a position's fraction over every move by whole pixels,
/// also where the subtraction in `f64` does not, across 0 and where the
/// offset makes up for the position; the origin moves by just those
/// pixels.
///
/// Catches: the bits of `x - x.floor()` as the key; a fraction rounded up
/// to a whole pixel that is not carried; truncation towards 0; a key of
/// the position and the offset apart.
#[test]
fn a_whole_pixel_move_keeps_the_key() {
    let card = shadow([60.0, 40.0], 8.0, 6.0);
    for f in [0.0, 0.1, 0.3, 0.5, 0.7, 0.999, 0.9999] {
        let base = Plan::new(&card, [f, 1.0 - f], 1.0).unwrap();
        for by in [1, 3, 10, 17, 100, 1001, -1, -2, -77] {
            let moved = [f + f64::from(by), 1.0 - f - f64::from(by)];
            let p = Plan::new(&card, moved, 1.0).unwrap();
            assert_eq!(p.key, base.key, "{f} moved by {by}");
            assert_eq!(p.origin, [base.origin[0] + by, base.origin[1] - by]);
            // The same place reached by the offset.
            let mut offset = card;
            offset.offset = [f64::from(by), -f64::from(by)];
            let q = Plan::new(&offset, [f, 1.0 - f], 1.0).unwrap();
            assert_eq!((q.key, q.origin), (p.key, p.origin), "{f} offset by {by}");
        }
        let half = Plan::new(&card, [f + 0.5, 1.0 - f], 1.0).unwrap();
        assert_ne!(half.key, base.key, "{f} moved by half a pixel");
    }
}

/// The key holds the caster and sigma as they are in pixels: a node of
/// half the lengths at twice the scale has the image, and each length, the
/// radius and sigma change the key by themselves.
///
/// Catches: a scale left out of sigma, the radius or the offset; a radius
/// not limited to half the shorter side.
#[test]
fn the_key_is_in_pixels() {
    let mut card = shadow([60.0, 40.0], 8.0, 6.0);
    card.offset = [1.5, 7.0];
    let at = [20.25, 30.5];
    let whole = Plan::new(&card, at, 1.0).unwrap();
    let half = ShapeShadow {
        caster: RoundRect {
            size: [30.0, 20.0],
            radius: 4.0,
        },
        offset: [0.75, 3.5],
        sigma: 3.0,
        ..card
    };
    assert_eq!(Plan::new(&half, at, 2.0), Some(whole));

    let with = |change: fn(&mut ShapeShadow)| {
        let mut s = card;
        change(&mut s);
        Plan::new(&s, at, 1.0).unwrap().key
    };
    let others = [
        with(|s| s.caster.size[0] += 0.01),
        with(|s| s.caster.size[1] += 0.01),
        with(|s| s.caster.radius += 0.01),
        with(|s| s.sigma += 0.01),
        with(|s| s.offset[0] += 0.25),
        with(|s| s.offset[1] += 0.25),
        Plan::new(&card, at, 1.01).unwrap().key,
    ];
    for (i, key) in others.into_iter().enumerate() {
        assert_ne!(key, whole.key, "change {i}");
    }
    assert_eq!(with(|s| s.color = Color::WHITE), whole.key);

    let most = with(|s| s.caster.radius = 20.0);
    assert_eq!(with(|s| s.caster.radius = 1e9), most);
}

/// Without area there is no plan. A sigma of 0 is drawn as the least one.
#[test]
fn degenerate_shadows() {
    for size in [[0.0, 40.0], [60.0, 0.0], [-1.0, 40.0]] {
        assert_eq!(Plan::new(&shadow(size, 8.0, 6.0), [0.0, 0.0], 1.0), None);
    }
    let sharp = |sigma| {
        let card = shadow([60.0, 40.0], 8.0, sigma);
        Plan::new(&card, [10.0, 10.0], 1.0).unwrap()
    };
    let least = Limits::DEFAULT.least_sigma;
    assert_eq!(sharp(0.0).key, sharp(least).key);
    assert_eq!(sharp(0.0).key.sigma, least);
}

/// What damage is taken from holds all that is drawn: the bounds are the
/// effect crate's, and the image lands inside them at every fraction and
/// level.
///
/// Catches: bounds without the texel; an origin rounded the other way.
#[test]
fn the_bounds_hold_the_image() {
    for sigma in [0.0, 1.0, 4.0, 5.0, 11.0, 23.0, 50.0] {
        for i in 0..40 {
            let f = f64::from(i) * 0.137;
            let mut card = shadow([31.7, 20.3], 5.0, sigma);
            card.offset = [2.5, -3.25];
            let p = Plan::new(&card, [f - 2.0, 9.0 - f], 1.0).unwrap();
            assert!(is_within(p.footprint(), &[p.bounds]), "sigma {sigma}, {f}");
        }
    }
    let mut card = shadow([32.0, 20.5], 5.0, 11.0);
    card.offset = [2.5, -3.25];
    let bounds = Plan::new(&card, [7.25, 9.5], 1.0).unwrap().bounds;
    let want = shadow_bounds([7.25, 9.5, 39.25, 30.0], card.offset, 11.0);
    assert_eq!(
        bounds,
        Rect::new(want.x0, want.y0, want.x1, want.y1),
        "design/022's bounds"
    );
}

/// The reference is right: over a rectangle it is the product of two
/// integrals known to 15 digits, it does not move with thinner strips, and
/// all of it together is the outline's area.
#[test]
fn the_reference_is_a_gaussian() {
    let square = Outline {
        at: [40.5, 40.5],
        size: [80.0, 80.0],
        radius: 0.0,
    };
    let g = gaussian(&square, 10.0, [122, 122], 1, 32.0);
    // Φ(0), Φ(1), Φ(2) at 0, 10 and 20 pixels inside both edges.
    for (at, phi) in [
        (40, 0.5),
        (50, 0.841_344_746_068_542_9),
        (60, 0.977_249_868_051_820_8),
    ] {
        assert!((g[at * 122 + at] - phi * phi).abs() < 1e-5, "at {at}");
    }
    let card = Outline {
        at: [30.3, 28.6],
        size: [51.0, 35.0],
        radius: 12.0,
    };
    let one = gaussian(&card, 3.0, [112, 92], 1, 32.0);
    let two = gaussian(&card, 3.0, [112, 92], 1, 64.0);
    let moved = one.iter().zip(&two).map(|(a, b)| (a - b).abs());
    assert!(moved.fold(0.0, f64::max) < 2e-5);
    let area = 51.0 * 35.0 - (4.0 - std::f64::consts::PI) * 144.0;
    assert!((two.iter().sum::<f64>() - area).abs() < 0.05);
}

/// The alpha of `card` drawn black by `cpu` on a transparent surface, at
/// every `step`-th pixel of every `step`-th row.
fn drawn(card: &ShadowNode, [w, h]: [usize; 2], step: usize) -> Vec<f64> {
    let size = SurfaceSize::new(w as u32, h as u32);
    let mut limits = Limits::DEFAULT;
    limits.display_areas = 100;
    let mut r = CpuRenderer::new();
    let cover = cover(&mut r, size);
    let shown = Shadows::new(size, limits).frame(&mut r, &[*card]).unwrap();
    assert!(shown.items[0].is_some(), "{card:?}: left out");
    let frame = frame_of(&shown, size, Color::TRANSPARENT, cover);
    let mut target = Target::new(size);
    r.render(&frame, TileSize::T16, &mut target).unwrap();
    let rows = target.as_bytes().chunks_exact(4 * w).step_by(step);
    rows.flat_map(|row| row.as_chunks::<4>().0.iter().step_by(step))
        .map(|p| f64::from(p[3]))
        .collect()
}

/// What is seen is the Gaussian to 4 levels of 255, over sizes from a chip
/// smaller than sigma to a window, corners from none to a half circle,
/// sigmas at both ends of every level, and fractions.
///
/// Catches: the caster half a texel or a fraction off its place; a corner
/// left square; texels read at their corners; the reach cut short; rows
/// and columns exchanged.
#[test]
fn what_is_drawn_is_a_gaussian_blur() {
    let mut worst = (0.0, String::new());
    for (size, step) in [
        ([10.0, 8.0], 1),
        ([48.0, 32.0], 1),
        ([51.0, 35.0], 1),
        ([33.0, 90.0], 1),
        ([301.0, 203.0], 3),
    ] {
        for sigma in [1.0, 2.4, 4.0, 4.99, 5.0, 8.0, 9.99, 10.0, 16.0, 20.0, 40.0] {
            for round in [0.0, 0.2, 0.5] {
                for f in [[0.0, 0.0], [0.3, 0.6], [0.8, 0.15]] {
                    let radius = round * f64::min(size[0], size[1]);
                    let margin = f64::from(reach(sigma)) + 6.0;
                    let at = [margin + f[0], margin + f[1]];
                    let card = ShadowNode {
                        shadow: shadow(size, radius, sigma),
                        position: at,
                        ..node(1)
                    };
                    let surface = size.map(|s| (s + 2.0 * margin) as usize + 1);
                    let seen = drawn(&card, surface, step);
                    let outline = Outline { at, size, radius };
                    let want = gaussian(&outline, sigma, surface, step, 32.0);
                    assert_eq!(seen.len(), want.len());
                    for (i, (s, w)) in seen.iter().zip(&want).enumerate() {
                        let off = (s - 255.0 * w).abs();
                        if off > worst.0 {
                            let columns = surface[0].div_ceil(step);
                            let (x, y) = (step * (i % columns), step * (i / columns));
                            let what = format!(
                                "{size:?} radius {radius} sigma {sigma} at {f:?}, pixel \
                                 ({x}, {y}): {s}, the Gaussian {:.2}",
                                255.0 * w
                            );
                            worst = (off, what);
                        }
                    }
                }
            }
        }
    }
    println!("the worst pixel is {:.2} levels off: {}", worst.0, worst.1);
    assert!(worst.0 <= BOUND, "{:.2} levels: {}", worst.0, worst.1);
}

/// What is seen is as wide as sigma says, at both ends of a level and at
/// each level: by least squares over the whole surface, how far it is from
/// the Gaussian along the way the Gaussian goes when its sigma grows. The
/// steps of 8 bits even out, so this is much finer than [`BOUND`], which
/// lets a sigma through that is over 1% off.
///
/// Catches: the filter's variance not taken off (1.5% of sigma at 2.5
/// texels), or the 1/4 of before D-114.
#[test]
fn the_width_is_sigmas() {
    let grown = 1.01;
    for sigma in [4.0, 5.0, 8.0, 10.0, 20.0, 40.0] {
        let size = [6.0 * sigma + 0.7, 5.0 * sigma + 0.2];
        let radius = 0.5 * sigma;
        let margin = f64::from(reach(sigma)) + 6.0;
        let at = [margin + 0.3, margin + 0.6];
        let card = ShadowNode {
            shadow: shadow(size, radius, sigma),
            position: at,
            ..node(1)
        };
        let surface = size.map(|s| (s + 2.0 * margin) as usize + 1);
        let seen = drawn(&card, surface, 1);
        let outline = Outline { at, size, radius };
        let want = gaussian(&outline, sigma, surface, 1, 32.0);
        let wider = gaussian(&outline, grown * sigma, surface, 1, 32.0);
        let (mut along, mut whole) = (0.0, 0.0);
        for ((s, w), g) in seen.iter().zip(&want).zip(&wider) {
            along += (s / 255.0 - w) * (g - w);
            whole += (g - w) * (g - w);
        }
        let off = (grown - 1.0) * along / whole;
        println!("sigma {sigma}: {:.3}% off", 100.0 * off);
        assert!(off.abs() < 0.001, "sigma {sigma}: {off} of it off");
    }
}

/// The offset and the scale move, enlarge and blur what is seen as they do
/// the node: held against the Gaussian of the outline in pixels.
///
/// Catches: an offset not scaled, or put on the caster's far side; a sigma
/// in the node's units.
#[test]
fn offset_and_scale_are_seen() {
    let mut n = node(1);
    n.shadow = shadow([40.0, 26.0], 6.0, 2.6);
    n.shadow.offset = [-3.0, 5.0];
    n.position = [30.3, 24.6];
    n.scale = 2.5;
    let surface = [180, 140];
    let outline = Outline {
        at: [30.3 - 7.5, 24.6 + 12.5],
        size: [100.0, 65.0],
        radius: 15.0,
    };
    let want = gaussian(&outline, 6.5, surface, 1, 32.0);
    let seen = drawn(&n, surface, 1);
    let off = seen.iter().zip(&want).map(|(s, w)| (s - 255.0 * w).abs());
    let off = off.fold(0.0, f64::max);
    assert!(off <= BOUND, "{off:.2} levels");
    assert_eq!(plan(&n).key.level(), 1);
}
