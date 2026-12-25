// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Scale, reach and regions: design/022, "Terms" and "Bounds" in section 1,
//! "Memory" in section 4. Expected values are worked out by hand.

mod common;

use common::{Rng, rect};
use shapeland_damage::PixelRect;
use shapeland_effects::{
    Ancestor, Backdrop, Draw, EffectFrame, Grid, Kernel, Limits, NodeId, Reads, Retention,
    SessionEdge, Slot, Surface, TexelRect, backdrop_root, blur_charge, draws_input, grow_damage,
    reach, shadow_bounds, working_level,
};

const FAR: PixelRect = PixelRect::new(-10_000, -10_000, 10_000, 10_000);

fn frame(bounds: PixelRect, origin: [i32; 2], sigma: [f64; 2], level: u32) -> EffectFrame {
    EffectFrame {
        draw: Draw::Effect,
        reads: Reads::Subtree,
        linear: [1.0, 0.0, 0.0, 1.0],
        fraction: [0.0; 2],
        target_scale: 1.0,
        kernel: Kernel { sigma, level },
        origin,
        bounds,
        clip: FAR,
        target: FAR,
        opacity: 1.0,
        damage: Vec::new(),
    }
}

/// From 2.5 pixels up, sigma is 2.5 to 5 texels.
///
/// Mutations: 2.5 as 2 (the rule before D-114); the floor as a ceiling or a
/// rounding; `<` for `<=` at a doubling.
#[test]
fn level_keeps_sigma_between_two_and_a_half_and_five_texels() {
    for (sigma, level) in [
        (0.1, 0),
        (2.4, 0),
        (2.5, 0),
        (4.0, 0),
        (4.999_999, 0),
        (5.0, 1),
        (8.0, 1),
        (9.999_999, 1),
        (10.0, 2),
        (16.0, 2),
        (20.0, 3),
        (39.999, 3),
        (40.0, 4),
        (64.0, 4),
        (80.0, 5),
    ] {
        assert_eq!(working_level(sigma), level, "sigma {sigma}");
    }
    let mut rng = Rng::new(1);
    for _ in 0..2_000 {
        let sigma = rng.real(2.5, 400.0);
        let texels = sigma / f64::from(1u32 << working_level(sigma));
        assert!((2.5..5.0).contains(&texels), "sigma {sigma}: {texels}");
    }
}

/// Mutations: the reach rounded down; ⌈3 sigma / 2^m⌉ rounded down; the two
/// axes exchanged.
#[test]
fn reach_is_three_sigma_rounded_up_and_so_is_its_count_of_texels() {
    for (sigma, pixels) in [(0.2, 1), (4.0, 12), (4.1, 13), (8.0, 24), (20.0, 60)] {
        assert_eq!(reach(sigma), pixels, "sigma {sigma}");
    }
    let kernel = Kernel {
        sigma: [20.0, 24.0],
        level: 3,
    };
    assert_eq!(kernel.reach(), [60, 72]);
    // 60 / 8 = 7.5; 72 / 8 = 9.
    assert_eq!(kernel.reach_texels(), [8, 9]);
}

/// Mutations: `<=` for `<`; the threshold written as a number in place of
/// the limit.
#[test]
fn a_very_small_sigma_draws_the_input() {
    let limits = Limits::DEFAULT;
    assert!(draws_input(0.0, &limits));
    assert!(draws_input(0.29, &limits));
    assert!(!draws_input(0.3, &limits));
    assert!(!draws_input(4.0, &limits));
    let wider = Limits {
        least_sigma: 0.5,
        ..limits
    };
    assert!(draws_input(0.4, &wider));
}

/// Texels are counted from the effect's origin, also to its left.
///
/// Mutations: division toward zero in place of the floor; the origin left
/// out; the half texel added at m = 0.
#[test]
fn a_grid_starts_at_the_effects_origin() {
    let grid = Grid {
        origin: [10, 20],
        level: 2,
    };
    // Relative to the origin: -11..1 and -20..-3, in texels of 4.
    let touched = grid.texels_touched(rect(-1, 0, 11, 17));
    assert_eq!(touched, TexelRect(rect(-3, -5, 1, 0)));
    assert_eq!(grid.pixels(touched), rect(-2, 0, 14, 20));
    assert_eq!(grid.pixels_shown_by(touched), rect(-4, -2, 16, 22));
    assert_eq!(touched.grown([1, 2]), TexelRect(rect(-4, -7, 2, 2)));

    let whole = Grid {
        origin: [10, 20],
        level: 0,
    };
    let same = whole.texels_touched(rect(-1, 0, 11, 17));
    assert_eq!(same, TexelRect(rect(-11, -20, 1, -3)));
    assert_eq!(whole.pixels_shown_by(same), rect(-1, 0, 11, 17));
}

/// The visible output, the output over it grown by a texel, the input over
/// that grown by the reach in texels.
///
/// Mutations: any one of the three growths left out; the reach in pixels
/// taken for texels; the visible output not cut.
#[test]
fn a_blurs_regions() {
    // Sigma 5: m = 1, reach 15 pixels, 8 texels.
    let mut f = frame(rect(10, 20, 50, 60), [10, 20], [5.0, 5.0], 1);
    let r = f.regions();
    assert_eq!(r.visible, rect(-5, 5, 65, 75));
    // Relative: -15..55 on both axes; texels -8..28, then -9..29.
    assert_eq!(r.output, TexelRect(rect(-9, -9, 29, 29)));
    // Texels -17..37, in pixels -34..74 from the origin.
    assert_eq!(r.input, rect(-24, -14, 84, 94));

    // The clips and the display cut the visible output, and it alone.
    f.clip = rect(0, 0, 40, 200);
    f.target = rect(0, 0, 200, 48);
    let r = f.regions();
    assert_eq!(r.visible, rect(0, 5, 40, 48));
    // Relative: -10..30 and -15..28; texels -5..15 and -8..14.
    assert_eq!(r.output, TexelRect(rect(-6, -9, 16, 15)));
    assert_eq!(r.input, rect(-18, -14, 58, 66));
}

/// Each axis has its own reach, in one grid.
///
/// Mutation: one reach for both axes.
#[test]
fn a_blurs_axes_are_apart() {
    let r = frame(rect(0, 0, 8, 8), [0, 0], [4.0, 0.0], 0).regions();
    assert_eq!(r.visible, rect(-12, 0, 20, 8));
    assert_eq!(r.output, TexelRect(rect(-13, -1, 21, 9)));
    assert_eq!(r.input, rect(-25, -1, 33, 9));
}

/// An effect cut away, or without content, needs nothing.
///
/// Mutation: grow an empty rect.
#[test]
fn an_effect_out_of_view_needs_nothing() {
    let mut f = frame(rect(10, 20, 50, 60), [10, 20], [5.0, 5.0], 1);
    f.target = rect(100, 0, 200, 100);
    let empty = frame(rect(10, 20, 10, 60), [10, 20], [5.0, 5.0], 1);
    for r in [f.regions(), empty.regions()] {
        assert!(r.visible.is_empty());
        assert!(r.output.0.is_empty());
        assert!(r.input.is_empty());
        assert_eq!(blur_charge(&r, 1).bytes(), 0);
    }
}

/// How an effect is drawn does not change what it needs: the decision to
/// draw it is taken from its charge.
///
/// Mutation: empty regions for `Draw::Input` or at opacity zero.
#[test]
fn regions_do_not_depend_on_how_the_effect_is_drawn() {
    let f = frame(rect(10, 20, 50, 60), [10, 20], [5.0, 5.0], 1);
    for draw in [Draw::Effect, Draw::Input, Draw::Nothing] {
        for opacity in [0.0, 0.5, 1.0] {
            let other = EffectFrame {
                draw,
                opacity,
                damage: vec![rect(12, 22, 13, 23)],
                ..f.clone()
            };
            assert_eq!(other.regions(), f.regions());
        }
    }
}

/// A backdrop blur's output is its region; its input is the region grown.
///
/// Mutation: grow a backdrop's visible output by the reach.
#[test]
fn a_backdrops_regions() {
    let mut f = frame(rect(10, 20, 50, 60), [10, 20], [5.0, 5.0], 1);
    f.reads = Reads::Backdrop(Backdrop {
        root: NodeId(1),
        grant: 0,
        clip: (7, 1),
        beneath: vec![NodeId(2)],
    });
    let r = f.regions();
    assert_eq!(r.visible, rect(10, 20, 50, 60));
    assert_eq!(r.output, TexelRect(rect(-1, -1, 21, 21)));
    assert_eq!(r.input, rect(-8, 2, 68, 78));
}

/// Both levels at four bytes; the first direction and the halvings at eight.
///
/// The first direction runs along x, so it covers the output's columns and
/// the input's rows: the second direction reads the rows above and below.
///
/// Mutations: scratch at four bytes (the rule before D-114); the halvings
/// left out, or one too many; the output at full size; the first direction
/// as large as the output.
#[test]
fn a_blurs_charge() {
    let r = frame(rect(10, 20, 50, 60), [10, 20], [5.0, 5.0], 1).regions();
    // Input 108 × 108 pixels, output 38 × 38 texels, one halving 54 × 54.
    assert_eq!(
        blur_charge(&r, 1).bytes(),
        108 * 108 * 4 + 38 * 38 * 4 + 38 * 54 * 8 + 54 * 54 * 8
    );
    // At m = 0 there is no halving.
    let r = frame(rect(0, 0, 8, 8), [0, 0], [4.0, 0.0], 0).regions();
    assert_eq!(blur_charge(&r, 0).bytes(), 58 * 10 * 4 + 34 * 10 * 12);

    // Each halving of the input counts once.
    let r = frame(rect(0, 0, 256, 512), [0, 0], [20.0, 20.0], 3).regions();
    let (input, output) = (r.input.area(), r.output.0.area());
    assert_eq!(input % 64, 0, "the input is made of whole texels");
    let columns = (r.output.0.x1 - r.output.0.x0) as u64;
    let first = columns * ((r.input.y1 - r.input.y0) / 8) as u64;
    assert!(first > output);
    assert_eq!(
        blur_charge(&r, 3).bytes(),
        4 * input + 4 * output + 8 * (first + input / 4 + input / 16 + input / 64)
    );
}

/// The caster moved by the offset, grown by the reach and a texel.
///
/// Mutations: no texel; a texel of one pixel at every scale; rounding to
/// nearest; the offset left out.
#[test]
fn a_shape_shadows_bounds() {
    // Sigma 8: reach 24, texels of 2 pixels.
    let at = |x: f64| shadow_bounds([x, 20.0, x + 400.0, 320.0], [0.0, 4.0], 8.0);
    assert_eq!(at(10.0), rect(-16, -2, 436, 350));
    assert_eq!(at(10.5), rect(-16, -2, 437, 350));
    // Sigma 2: reach 6, texels of a pixel.
    assert_eq!(
        shadow_bounds([0.0, 0.0, 10.0, 10.0], [0.0, 0.0], 2.0),
        rect(-7, -7, 17, 17)
    );
}

fn ancestor(node: u64) -> Ancestor {
    Ancestor {
        node: NodeId(node),
        effect: false,
        opacity: 1.0,
        lifted: false,
        edge: SessionEdge::Inside,
    }
}

/// What makes a backdrop root (section 6; section 4's fifth stale case
/// needs it).
///
/// Mutations: any one of the four conditions left out; the outermost taken
/// in place of the nearest; a grant that skips the embedder's own root.
#[test]
fn a_backdrop_reads_up_to_the_nearest_root() {
    let session = |node, granted| Ancestor {
        edge: SessionEdge::Root { granted },
        ..ancestor(node)
    };
    let plain = [session(1, false), ancestor(2), ancestor(3)];
    assert_eq!(backdrop_root(&plain), Some(NodeId(1)));
    assert_eq!(backdrop_root(&[]), None);

    let with = |change: fn(&mut Ancestor)| {
        let mut path = plain;
        change(&mut path[1]);
        backdrop_root(&path)
    };
    assert_eq!(with(|a| a.effect = true), Some(NodeId(2)));
    assert_eq!(with(|a| a.opacity = 0.99), Some(NodeId(2)));
    assert_eq!(with(|a| a.lifted = true), Some(NodeId(2)));

    // An embedded session stops at its own root unless granted more, and
    // then no further than its embedder may read.
    for (outer, inner, root) in [
        (false, false, 5),
        (false, true, 3),
        (true, true, 1),
        (true, false, 5),
    ] {
        let path = [
            session(1, false),
            ancestor(2),
            session(3, outer),
            ancestor(4),
            session(5, inner),
            ancestor(6),
        ];
        assert_eq!(backdrop_root(&path), Some(NodeId(root)));
    }
}

/// Sigmas far past any use: nothing overflows, and what is needed or changed
/// covers all there is. Run it with overflow checks too (the dev profile).
///
/// Mutations: a reach or a texel's side in wrapping integers; edges that
/// wrap in place of stopping at the ends of `i32`.
#[test]
fn a_very_large_sigma_covers_everything() {
    let view = rect(-50, -40, 200, 100);
    let edge = i32::MAX - 10;
    let mut levels = Vec::new();
    for sigma in [1e3, 1e5, 1e8, 7e8, 1.5e9, 1e10, 1e15, 1e40, 1e300, f64::MAX] {
        let level = working_level(sigma);
        levels.push(level);
        assert!(reach(sigma) >= 3_000, "sigma {sigma}");
        for (sigma, level) in [
            ([sigma, sigma], level),
            ([sigma, 1.0], 0),
            ([3.0, sigma], 0),
        ] {
            for origin in [[10, 20], [-edge, edge]] {
                let what = format!("sigma {sigma:?}, m {level}, at {origin:?}");
                let kernel = Kernel { sigma, level };
                let at = |r: PixelRect| {
                    // Near the ends of i32, the parts of a rect that exist.
                    let [x, y] = origin.map(i64::from);
                    let to = |v: i32, by: i64| {
                        (i64::from(v) + by).clamp(i32::MIN.into(), i32::MAX.into()) as i32
                    };
                    rect(to(r.x0, x), to(r.y0, y), to(r.x1, x), to(r.y1, y))
                };
                let content = at(rect(0, 0, 9, 9));
                let mut f = frame(content, origin, sigma, level);
                f.clip = at(view);
                f.target = at(view);
                let r = f.regions();
                // Of the wide axes, all of the view.
                let wide = |axis: usize, r: PixelRect| match axis {
                    0 => (r.x0, r.x1),
                    _ => (r.y0, r.y1),
                };
                let changed = grow_damage(content, origin, &kernel, f.clip);
                for axis in (0..2).filter(|a| sigma[*a] > 100.0) {
                    assert_eq!(wide(axis, r.visible), wide(axis, f.clip), "{what}");
                    assert_eq!(wide(axis, changed.landing), wide(axis, f.clip), "{what}");
                }
                assert!(!r.output.0.is_empty(), "{what}");
                assert!(r.input.contains(r.visible), "{what}: {:?}", r.input);
                assert!(!changed.output.0.is_empty(), "{what}");
                // A charge that wrapped would pass for a small one.
                let least = r.input.area().saturating_mul(4);
                assert!(blur_charge(&r, level).bytes() >= least, "{what}");

                let slot = Slot {
                    effect: NodeId(1),
                    surface: Surface::Display(0),
                };
                let mut kept = Retention::new();
                assert!(!kept.frame(slot, &f).output.is_empty(), "{what}");
                f.damage = vec![content];
                assert!(!kept.frame(slot, &f).output.is_empty(), "{what}");
                f.damage.clear();
                assert!(kept.frame(slot, &f).output.is_empty(), "{what}: at rest");
                assert!(kept.kept(slot).bytes() > 0, "{what}");
                f.draw = Draw::Nothing;
                kept.frame(slot, &f);
                kept.trim(0);
                assert_eq!(kept.kept(slot).bytes(), 0, "{what}");
            }
        }
        let shadow = shadow_bounds([0.0, 0.0, 9.0, 9.0], [1.0, 1.0], sigma);
        assert!(shadow.contains(rect(-2_900, -2_900, 2_900, 2_900)));
    }
    assert!(levels.is_sorted(), "{levels:?}");
}
