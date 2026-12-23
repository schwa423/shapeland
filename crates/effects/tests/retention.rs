// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a frame computes and what it damages: the table of design/022,
//! section 4 ("Free, by the same rule"), and that of section 5. That
//! nothing is stale is tested in `stale.rs`; here, that nothing is done
//! for nothing.
//!
//! Where the design does not say, no test asks: whether an input that is
//! missing or damaged is made again while the output is a hit; how much
//! more than it needs a level keeps; which level of an effect goes first
//! when bytes run out.

mod common;

use std::collections::BTreeSet;

use common::{Cell, cells_of, moved, rect};
use shapeland_damage::PixelRect;
use shapeland_effects::{
    Backdrop, Draw, EffectFrame, Kernel, Level, NodeId, Reads, Retention, Slot, Surface, Work,
    grow_damage,
};

const FAR: PixelRect = PixelRect::new(-10_000, -10_000, 10_000, 10_000);
const DISPLAY: PixelRect = PixelRect::new(0, 0, 200, 100);

fn slot(node: u64) -> Slot {
    Slot {
        effect: NodeId(node),
        surface: Surface::Display(0),
    }
}

/// Sigma 8 (m = 1, reach 24 pixels, 12 texels) over 40 × 40 pixels.
fn blur() -> EffectFrame {
    EffectFrame {
        draw: Draw::Effect,
        reads: Reads::Subtree,
        linear: [1.0, 0.0, 0.0, 1.0],
        fraction: [0.0; 2],
        target_scale: 1.0,
        kernel: even(8.0, 1),
        origin: [60, 30],
        bounds: rect(60, 30, 100, 70),
        clip: FAR,
        target: DISPLAY,
        opacity: 1.0,
        damage: Vec::new(),
    }
}

fn even(sigma: f64, level: u32) -> Kernel {
    Kernel {
        sigma: [sigma; 2],
        level,
    }
}

/// `f` moved with its content.
fn at(f: &EffectFrame, by: [i32; 2]) -> EffectFrame {
    EffectFrame {
        origin: [f.origin[0] + by[0], f.origin[1] + by[1]],
        bounds: moved(f.bounds, by),
        ..f.clone()
    }
}

fn input(w: &Work) -> BTreeSet<Cell> {
    cells_of(w.input.iter().copied())
}

fn output(w: &Work) -> BTreeSet<Cell> {
    cells_of(w.output.iter().map(|t| t.0))
}

fn landing(w: &Work) -> BTreeSet<Cell> {
    cells_of(w.landing.iter().copied())
}

fn both(a: PixelRect, b: PixelRect) -> BTreeSet<Cell> {
    cells_of([a, b])
}

/// A retention that has drawn `f` once.
fn having(f: &EffectFrame) -> Retention {
    let mut kept = Retention::new();
    kept.frame(slot(1), f);
    kept
}

fn assert_hit(w: &Work, what: &str) {
    assert!(input(w).is_empty(), "{what}: renders {:?}", w.input);
    assert!(output(w).is_empty(), "{what}: blurs {:?}", w.output);
}

fn assert_whole_miss(w: &Work, f: &EffectFrame, what: &str) {
    let r = f.regions();
    assert_eq!(input(w), cells_of([r.input]), "{what}: input");
    assert_eq!(output(w), cells_of([r.output.0]), "{what}: output");
}

/// The first frame makes both levels over what it needs; at rest there is
/// nothing to do and no damage.
///
/// Mutations: the pending damage of a level not cleared when it is made; a
/// level made and not recorded.
#[test]
#[ignore = "e4"]
fn a_miss_then_rest() {
    let f = blur();
    let mut kept = Retention::new();
    let first = kept.frame(slot(1), &f);
    assert_whole_miss(&first, &f, "first");
    assert_eq!(landing(&first), cells_of([f.regions().visible]));
    for _ in 0..3 {
        let rest = kept.frame(slot(1), &f);
        assert_hit(&rest, "at rest");
        assert!(landing(&rest).is_empty());
    }
}

/// Free: opacity, a whole-pixel move and a clip change while the needed
/// region stays inside the recorded one. The damage is the visible output,
/// old and new.
///
/// Mutations: the opacity or the origin in a key; the old place left out
/// of the damage; the new one.
#[test]
#[ignore = "e4"]
fn opacity_moves_and_clips_are_free() {
    let f = blur();
    let visible = |f: &EffectFrame| f.regions().visible;

    let faded = EffectFrame {
        opacity: 0.5,
        ..f.clone()
    };
    let w = having(&f).frame(slot(1), &faded);
    assert_hit(&w, "opacity");
    assert_eq!(landing(&w), cells_of([visible(&f)]));

    let slid = at(&f, [7, -3]);
    let w = having(&f).frame(slot(1), &slid);
    assert_hit(&w, "a whole-pixel move");
    assert_eq!(landing(&w), both(visible(&f), visible(&slid)));

    let cut = EffectFrame {
        clip: rect(50, 0, 80, 100),
        ..f.clone()
    };
    let w = having(&f).frame(slot(1), &cut);
    assert_hit(&w, "a tighter clip");
    assert_eq!(landing(&w), both(visible(&f), visible(&cut)));
}

/// A scrolling blur makes only the strip that comes into view.
///
/// Mutations: a region that is not covered counted as a whole miss; the
/// strip of the output without its reach in the input.
#[test]
#[ignore = "e4"]
fn a_scroll_makes_a_strip() {
    let f = EffectFrame {
        bounds: rect(0, 0, 1000, 40),
        origin: [0, 0],
        clip: rect(50, 0, 150, 40),
        ..blur()
    };
    let scrolled = at(&f, [-6, 0]);
    let w = having(&f).frame(slot(1), &scrolled);
    let (was, is) = (f.regions(), scrolled.regions());
    let new_texels = &cells_of([is.output.0]) - &cells_of([was.output.0]);
    // 6 pixels are 3 texels.
    assert_eq!(new_texels.len() as i64, 3 * is.output.0.height());
    assert_eq!(output(&w), new_texels);
    // The input is laid out from the origin, which moved.
    let old_input = moved(was.input, [-6, 0]);
    assert_eq!(input(&w), &cells_of([is.input]) - &cells_of([old_input]));
}

/// A change of sigma alone remakes the output from the kept input, while m
/// is the same and the reach no longer.
///
/// Mutations: the kernel in the input's key; the kernel not in the
/// output's; sigma compared on one axis.
#[test]
#[ignore = "e4"]
fn a_change_of_sigma_keeps_the_input() {
    let f = blur();
    for kernel in [
        even(7.0, 1),
        Kernel {
            sigma: [8.0, 7.5],
            level: 1,
        },
    ] {
        let other = EffectFrame {
            kernel,
            ..f.clone()
        };
        let w = having(&f).frame(slot(1), &other);
        assert!(input(&w).is_empty(), "{kernel:?}");
        assert_eq!(output(&w), cells_of([other.regions().output.0]));
        let (old, new) = (f.regions().visible, other.regions().visible);
        assert_eq!(landing(&w), both(old, new));
    }
}

/// What a level reads is its key: a change of any part is a whole miss.
///
/// Mutations: any one part left out of the key; one record for a display
/// and a capture.
#[test]
#[ignore = "e4"]
fn a_change_of_what_is_read_is_a_miss() {
    let f = blur();
    let change = |change: fn(&mut EffectFrame)| {
        let mut other = f.clone();
        change(&mut other);
        other
    };
    for (what, other) in [
        ("scale", change(|f| f.linear = [1.5, 0.0, 0.0, 1.5])),
        ("fraction in x", change(|f| f.fraction[0] = 0.5)),
        ("fraction in y", change(|f| f.fraction[1] = 0.5)),
        ("the target's scale", change(|f| f.target_scale = 2.0)),
    ] {
        let w = having(&f).frame(slot(1), &other);
        assert_whole_miss(&w, &other, what);
        let visible = f.regions().visible;
        assert_eq!(
            landing(&w),
            both(visible, other.regions().visible),
            "{what}"
        );
    }

    let mut kept = having(&f);
    let capture = Slot {
        surface: Surface::Capture(0),
        ..slot(1)
    };
    assert_whole_miss(&kept.frame(capture, &f), &f, "a capture");
    assert_whole_miss(&kept.frame(slot(2), &f), &f, "another effect");
    assert_hit(&kept.frame(slot(1), &f), "the display after a capture");
}

/// Content that changes inside is rendered where it changed; the output and
/// the target change by section 5's rule.
///
/// Mutations: the input rendered over the grown damage; the output over the
/// damage alone; the landing not grown.
#[test]
#[ignore = "e4"]
fn content_damage_is_grown_once() {
    let f = blur();
    let change = rect(71, 40, 74, 42);
    let edited = EffectFrame {
        damage: vec![change],
        ..f.clone()
    };
    let w = having(&f).frame(slot(1), &edited);
    let r = f.regions();
    let grown = grow_damage(change, f.origin, &f.kernel, r.visible);
    assert_eq!(input(&w), cells_of([change]));
    let changed = grown.output.0.intersection(r.output.0);
    assert_eq!(output(&w), cells_of([changed]));
    assert_eq!(landing(&w), cells_of([grown.landing]));
}

/// The landing is cut by the clips and not by what the target needs: an
/// enclosing effect may keep more.
///
/// Mutation: the landing cut to `target`.
#[test]
#[ignore = "e4"]
fn a_landing_goes_past_the_needed_region() {
    let f = EffectFrame {
        target: rect(0, 0, 60, 100),
        clip: rect(0, 0, 90, 100),
        ..blur()
    };
    let change = rect(80, 40, 82, 42);
    let edited = EffectFrame {
        damage: vec![change],
        ..f.clone()
    };
    let w = having(&f).frame(slot(1), &edited);
    let grown = grow_damage(change, f.origin, &f.kernel, f.clip);
    assert!(grown.landing.x1 > f.target.x1);
    let within: BTreeSet<Cell> = cells_of([grown.landing]);
    assert!(within.is_subset(&landing(&w)), "{:?}", w.landing);
    assert!(landing(&w).iter().all(|c| c.0 < f.clip.x1));
}

/// Starting or ceasing to be drawn damages the visible output; while an
/// effect is drawn as its input, damage lands as it is.
///
/// Mutations: no damage on a toggle; damage grown while fallen back.
#[test]
#[ignore = "e4"]
fn a_fallback_lands_as_its_input() {
    let f = blur();
    let visible = f.regions().visible;
    let mut kept = having(&f);
    let fallen = EffectFrame {
        draw: Draw::Input,
        ..f.clone()
    };
    let w = kept.frame(slot(1), &fallen);
    assert_hit(&w, "fallen back");
    assert_eq!(landing(&w), cells_of([visible]));

    let change = rect(71, 40, 74, 42);
    let edited = EffectFrame {
        damage: vec![change],
        ..fallen
    };
    let w = kept.frame(slot(1), &edited);
    assert_hit(&w, "changed while fallen back");
    assert_eq!(landing(&w), cells_of([change]));

    assert_eq!(landing(&kept.frame(slot(1), &f)), cells_of([visible]));

    let hidden = EffectFrame {
        draw: Draw::Nothing,
        ..f.clone()
    };
    let w = kept.frame(slot(1), &hidden);
    assert_hit(&w, "hidden");
    assert_eq!(landing(&w), cells_of([visible]));
    let w = kept.frame(slot(1), &hidden);
    assert!(landing(&w).is_empty(), "still hidden");
}

/// A level with damage pending on over half its region is dropped, one with
/// less is not; damage that falls twice on a place counts once.
///
/// Mutations: the areas of damage summed; the region's half compared the
/// other way; the output's grown damage compared with the input's region.
#[test]
#[ignore = "e4"]
fn a_level_mostly_damaged_is_dropped() {
    let f = blur();
    let region = f.regions().input;
    let hidden_with = |damage: Vec<PixelRect>| {
        let mut kept = having(&f);
        for d in damage {
            let hidden = EffectFrame {
                draw: Draw::Nothing,
                damage: vec![d],
                ..f.clone()
            };
            kept.frame(slot(1), &hidden);
        }
        kept.kept(slot(1))
    };
    let kept = hidden_with(vec![]);
    let recorded = kept.input.expect("the input is held");
    assert!(recorded.contains(moved(region, [-f.origin[0], -f.origin[1]])));

    // Rows of whatever region is recorded, on the target.
    let r = moved(recorded, f.origin);
    let rows = |from: i64, to: i64| rect(r.x0, r.y0 + from as i32, r.x1, r.y0 + to as i32);
    let half = r.height() / 2;
    assert!(hidden_with(vec![rows(0, half + 1)]).input.is_none());
    assert!(hidden_with(vec![rows(0, half - 1)]).input.is_some());
    let third = r.height() / 3;
    let twice = hidden_with(vec![rows(0, third), rows(0, third)]);
    assert!(twice.input.is_some(), "one place counted twice");
    // Two thirds, in two frames.
    let two = hidden_with(vec![rows(0, third), rows(third, 2 * third)]);
    assert!(two.input.is_none(), "damage of two frames");

    // A small change keeps the input, whatever it does to the output.
    let small = hidden_with(vec![rect(78, 48, 82, 52)]);
    assert!(small.input.is_some());
}

/// Levels of undrawn effects go when bytes run out, the least recently
/// drawn first; those of drawn effects stay.
///
/// Mutations: the most recently drawn first; drawn effects dropped; the
/// order in which effects were made.
#[test]
#[ignore = "e4"]
fn undrawn_levels_go_least_recently_drawn_first() {
    let f = blur();
    let hidden = EffectFrame {
        draw: Draw::Nothing,
        ..f.clone()
    };
    let mut kept = Retention::new();
    for node in 1..=4 {
        kept.frame(slot(node), &f);
    }
    // Drawn last: 3, then 1, then 2; 4 is still drawn.
    for (node, drawn) in [(3, 2), (1, 3), (2, 4), (4, 9)] {
        for i in 0..6 {
            kept.frame(slot(node), if i < drawn { &f } else { &hidden });
        }
    }
    let one = kept.kept(slot(2)).bytes();
    let r = f.regions();
    assert!(one >= 4 * (r.input.area() + r.output.0.area()));

    let holds = |kept: &Retention| {
        [1, 2, 3, 4].map(|n| {
            let k = kept.kept(slot(n));
            k.input.is_some() && k.output.is_some()
        })
    };
    kept.trim(3 * one);
    assert_eq!(holds(&kept), [true; 4]);
    kept.trim(2 * one);
    assert_eq!(holds(&kept), [true, true, false, true]);
    kept.trim(one);
    assert_eq!(holds(&kept), [false, true, false, true]);
    kept.trim(0);
    for node in 1..=3 {
        assert_eq!(kept.kept(slot(node)).bytes(), 0, "node {node}");
    }
    assert_hit(&kept.frame(slot(4), &f), "a drawn effect");
    assert_whole_miss(&kept.frame(slot(1), &f), &f, "a trimmed one");
}

/// A dropped output is made from the kept input; a forgotten effect starts
/// anew.
///
/// Mutation: `drop_level` drops both.
#[test]
#[ignore = "e4"]
fn levels_are_dropped_apart() {
    let f = blur();
    let mut kept = having(&f);
    kept.drop_level(slot(1), Level::Output);
    let held = kept.kept(slot(1));
    assert!(held.input.is_some() && held.output.is_none());
    let w = kept.frame(slot(1), &f);
    assert!(input(&w).is_empty());
    assert_eq!(output(&w), cells_of([f.regions().output.0]));

    kept.forget(slot(1));
    let w = kept.frame(slot(1), &f);
    assert_whole_miss(&w, &f, "forgotten");
    assert_eq!(landing(&w), cells_of([f.regions().visible]));
}

/// A backdrop's levels record what they read: each part alone is a miss, as
/// is a move by whole pixels; opacity of its own and what is at rest are
/// not.
///
/// Mutations: any one of root, grant, clip, order or place left out.
#[test]
#[ignore = "e4"]
fn a_backdrop_misses_when_what_it_read_changes() {
    let read = Backdrop {
        root: NodeId(100),
        grant: 0,
        clip: (7, 1),
        beneath: vec![NodeId(5), NodeId(6)],
    };
    let with = |b: Backdrop| EffectFrame {
        reads: Reads::Backdrop(b),
        ..blur()
    };
    let f = with(read.clone());
    assert_hit(&having(&f).frame(slot(1), &f), "at rest");
    let faded = EffectFrame {
        opacity: 0.5,
        ..f.clone()
    };
    assert_hit(&having(&f).frame(slot(1), &faded), "its own opacity");

    for (what, other) in [
        (
            "root",
            with(Backdrop {
                root: NodeId(101),
                ..read.clone()
            }),
        ),
        (
            "grant",
            with(Backdrop {
                grant: 1,
                ..read.clone()
            }),
        ),
        (
            "clip's revision",
            with(Backdrop {
                clip: (7, 2),
                ..read.clone()
            }),
        ),
        (
            "clip",
            with(Backdrop {
                clip: (8, 1),
                ..read.clone()
            }),
        ),
        (
            "order",
            with(Backdrop {
                beneath: vec![NodeId(6), NodeId(5)],
                ..read.clone()
            }),
        ),
        ("place", at(&f, [4, 0])),
    ] {
        let w = having(&f).frame(slot(1), &other);
        assert_whole_miss(&w, &other, what);
        let (old, new) = (f.regions().visible, other.regions().visible);
        assert_eq!(landing(&w), both(old, new), "{what}");
    }
}
