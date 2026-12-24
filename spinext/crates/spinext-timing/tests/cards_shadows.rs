// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is kept of the shadows from frame to frame (design/022, sections 1,
//! 4 and 5, predictions P3 and P8; step e5), on `cpu`. Nearly every test
//! draws through [`Desk::show`], which draws a frame's damage alone onto
//! the frames before and compares the whole surface with a drawing from
//! nothing: P8, and that no damage is missing.

#![cfg(target_os = "macos")]

mod cards_common;

use cards_common::{Desk, Random, is_within, meet, node, plan};
use shapeland_effects::{
    Charge, Conditions, Entry, Limits, NodeId, SessionId, ShadowEntry, Verdict, decide,
};
use spinext_core::{Color, Rect, SurfaceSize};
use spinext_timing::cards::shadow::{Plan, ShadowNode};

const SIZE: SurfaceSize = SurfaceSize::new(200, 160);

fn desk() -> Desk {
    Desk::new(SIZE, Limits::DEFAULT)
}

type Change = (&'static str, fn(&mut ShadowNode));

/// What an image is made from.
const REMAKES: [Change; 12] = [
    ("width, the image's size kept", |n| {
        n.shadow.caster.size[0] += 0.25;
    }),
    ("width", |n| n.shadow.caster.size[0] += 9.0),
    ("height", |n| n.shadow.caster.size[1] -= 7.5),
    ("radius", |n| n.shadow.caster.radius = 15.0),
    ("sigma", |n| n.shadow.sigma = 3.7),
    ("sigma, another level", |n| n.shadow.sigma = 6.0),
    ("offset by a fraction", |n| n.shadow.offset[1] += 0.5),
    ("a move by a fraction in x", |n| n.position[0] += 0.5),
    ("a move by a fraction in y", |n| n.position[1] += 0.25),
    ("scale", |n| n.scale = 1.25),
    ("scale and size", |n| {
        n.scale = 1.5;
        n.shadow.caster.size = [50.0, 30.0];
    }),
    ("sigma and colour", |n| {
        n.shadow.sigma = 5.5;
        n.shadow.color = Color::new(90, 0, 0, 180);
    }),
];

/// What it is not made from.
const KEEPS: [Change; 7] = [
    ("colour", |n| n.shadow.color = Color::new(0, 60, 120, 200)),
    ("opacity", |n| n.opacity = 100),
    ("a move by whole pixels", |n| {
        n.position[0] += 13.0;
        n.position[1] -= 7.0;
    }),
    ("offset by whole pixels", |n| n.shadow.offset[1] += 5.0),
    ("partly off the surface", |n| n.position[0] -= 80.0),
    ("a clip through it", |n| n.clip = Rect::new(60, 0, 90, 70)),
    ("move, colour and opacity", |n| {
        n.position[1] += 21.0;
        n.shadow.color = Color::new(120, 0, 60, 200);
        n.opacity = 200;
    }),
];

/// Section 5's two rows and P3's first sentence: after each change of what
/// an image is made from the shadow is the new one at once, and the old one
/// at once when the change is taken back; after each other change nothing
/// is written. Every change damages something, and nothing outside the old
/// and the new bounds; the shadow beside it is left alone.
///
/// Catches: any part left out of the key, or put in that is free; an image
/// of the same size not written again; damage of the new place alone.
#[test]
fn each_change_is_shown_at_once() {
    let beside = ShadowNode {
        position: [120.0, 100.0],
        ..node(2)
    };
    let changes = REMAKES.iter().map(|c| (c, true));
    for (&(what, change), remakes) in changes.chain(KEEPS.iter().map(|c| (c, false))) {
        let mut d = desk();
        let before = node(1);
        let mut after = before;
        change(&mut after);
        let first = d.show(&[before, beside], what);
        assert_eq!(first.made, [NodeId(1), NodeId(2)], "{what}");
        let bounds = [plan(&before).bounds, plan(&after).bounds];
        for (n, way) in [(after, "made"), (before, "taken back")] {
            let what = format!("{what}, {way}");
            let old = d.target.as_bytes().to_vec();
            let log = d.r.log;
            let shown = d.show(&[n, beside], &what);
            assert_ne!(d.target.as_bytes(), old, "{what}: nothing is seen of it");
            for r in &shown.damage {
                let on = meet(*r, Rect::of_surface(SIZE));
                assert!(is_within(on, &bounds), "{what}: {r:?} is damaged");
            }
            if remakes {
                assert_eq!(shown.made, [NodeId(1)], "{what}");
                assert_eq!(d.r.log.written, log.written + 1, "{what}");
            } else {
                assert_eq!(shown.made, [], "{what}");
                assert_eq!(d.r.log, log, "{what}: a kept image costs nothing");
            }
            assert_eq!(d.shadows.kept(n.node).unwrap().key, plan(&n).key);
        }
    }
}

/// A frame like the one before costs nothing and damages nothing.
///
/// Catches: damage or a write a frame for a shadow at rest.
#[test]
fn a_frame_at_rest_does_nothing() {
    let mut d = desk();
    let nodes = [node(1), node(2), node(3)].map(|mut n| {
        n.position[0] += 9.0 * n.node.0 as f64;
        n
    });
    let first = d.show(&nodes, "the first frame");
    let log = d.r.log;
    for f in 0..3 {
        let shown = d.show(&nodes, "at rest");
        assert_eq!(shown.items, first.items, "frame {f}");
        assert_eq!(shown.made, [], "frame {f}");
        assert!(shown.damage.iter().all(Rect::is_empty), "frame {f}");
    }
    assert_eq!(d.r.log, log);
}

/// A slide by whole pixels remakes nothing, however long, across the
/// surface's edges and 0, from a position whose fraction `f64` does not
/// keep; it goes on with the same image.
///
/// Catches: a key of the fraction's bits; an image cut to the surface; an
/// image let go when the shadow leaves the surface, or remade when it is
/// back.
#[test]
fn a_slide_by_whole_pixels_remakes_nothing() {
    let mut d = desk();
    let mut n = node(1);
    n.position = [-150.7, 30.3];
    d.show(&[n], "off the surface");
    n.position[0] += 120.0;
    assert_eq!(d.show(&[n], "coming in").made.len(), 1);
    let kept = d.shadows.kept(n.node).unwrap();
    let log = d.r.log;
    let mut left = 0;
    for step in 0..100 {
        n.position[0] += if step < 60 { 5.0 } else { -7.0 };
        n.position[1] += [1.0, 0.0, -1.0, 0.0][step % 4];
        let shown = d.show(&[n], &format!("step {step}"));
        assert_eq!(shown.made, [], "step {step}");
        left += u32::from(shown.items[0].is_none());
    }
    assert!(left > 0, "it never left the surface");
    assert_eq!(d.r.log, log);
    assert_eq!(d.shadows.kept(n.node), Some(kept));
}

/// Hidden, a shadow is damage where it was, nothing is made for it though
/// it changes, and it is back as it now is: from its image if it is the
/// same, else from a new one.
///
/// Catches: an image marked made while hidden; the change forgotten; an
/// image made for nobody; a hide or a show without damage.
#[test]
fn hidden_changed_and_back() {
    let hides: [Change; 4] = [
        ("opacity 0", |n| n.opacity = 0),
        ("clipped away", |n| n.clip = Rect::new(0, 0, 5, 5)),
        ("an empty clip", |n| n.clip = Rect::new(90, 90, 60, 60)),
        ("off the surface", |n| n.position[0] += 1000.0),
    ];
    for (what, hide) in hides {
        let mut d = desk();
        let seen = node(1);
        let mut hidden = seen;
        hide(&mut hidden);
        d.show(&[seen], what);
        let log = d.r.log;
        let shown = d.show(&[hidden], what);
        assert_eq!(shown.items, [None], "{what}");
        d.show(&[seen], &format!("{what}, then back"));
        assert_eq!(d.r.log, log, "{what}, then back");

        d.show(&[hidden], what);
        hidden.shadow.caster.size = [44.0, 52.0];
        let shown = d.show(&[hidden], &format!("{what} and changed"));
        assert_eq!(shown.made, [], "{what} and changed");
        assert_eq!(d.r.log, log, "{what} and changed");
        let mut back = seen;
        back.shadow.caster.size = [44.0, 52.0];
        let shown = d.show(&[back], &format!("{what}, changed, then back"));
        assert_eq!(shown.made, [NodeId(1)], "{what}, changed, then back");
    }
}

/// Sigma 4, then 9 while hidden, then 4 again: the image is the one of 4.
/// Two nodes that exchange all they are exchange their pictures.
///
/// Catches: a key compared with the last frame's in place of the image's;
/// an image found by its place in the list.
#[test]
fn a_parameter_that_returns() {
    let mut d = desk();
    let mut n = node(1);
    d.show(&[n], "sigma 4");
    n.shadow.sigma = 9.0;
    d.show(&[n], "sigma 9");
    n.opacity = 0;
    d.show(&[n], "sigma 9, hidden");
    n.shadow.sigma = 4.0;
    d.show(&[n], "sigma 4, hidden");
    n.opacity = 255;
    d.show(&[n], "sigma 4 again");

    let (mut a, mut b) = (node(1), node(2));
    b.position = [110.0, 70.0];
    b.shadow.sigma = 9.0;
    b.shadow.caster.size = [30.0, 50.0];
    d.show(&[a, b], "two");
    std::mem::swap(&mut a.node, &mut b.node);
    d.show(&[a, b], "exchanged");
    std::mem::swap(&mut a.node, &mut b.node);
    d.show(&[a, b], "back");
}

/// A node that is gone leaves neither an image nor a pixel, and is as new
/// when it is back.
///
/// Catches: a leak of images; a removed shadow left on the surface.
#[test]
fn a_node_that_is_gone_is_forgotten() {
    let mut d = desk();
    let (a, mut b) = (node(1), node(2));
    b.position = [90.0, 80.0];
    d.show(&[a, b], "both");
    assert_eq!(d.r.images.len(), 2);
    d.show(&[b], "one");
    assert_eq!(d.shadows.kept(a.node), None);
    assert_eq!(d.r.images.len(), 1);
    assert_eq!(d.show(&[a, b], "both again").made, [a.node]);
    d.show(&[], "none");
    assert!(d.r.images.is_empty());
    assert_eq!(d.shadows.bytes(), 0);
}

/// Growing and shrinking a hundred times holds one image, whose bytes are
/// those reported.
///
/// Catches: the image of the old size not released.
#[test]
fn a_changing_size_holds_one_image() {
    let mut d = desk();
    let mut n = node(1);
    for step in 0..100 {
        let t = f64::from(step - 50).abs();
        n.shadow.caster.size = [20.0 + t, 70.0 - t];
        d.show(&[n], &format!("step {step}"));
        assert_eq!(d.r.images.len(), 1, "step {step}");
        assert_eq!(d.shadows.bytes(), plan(&n).bytes(), "step {step}");
    }
}

/// An image whose write failed does not count as made, and what the failed
/// frame would have damaged is still to be drawn.
///
/// Catches: the key recorded before the write; damage given out with the
/// error and lost.
#[test]
fn a_failed_write_is_not_kept() {
    for fails in 0..2 {
        let mut d = desk();
        let (mut a, mut b) = (node(1), node(2));
        b.position = [100.0, 90.0];
        d.show(&[a, b], "before");
        a.shadow.caster.radius = 20.0;
        a.position[0] += 4.0;
        b.shadow.sigma = 3.0;
        b.position[1] -= 30.0;
        d.r.fail_after = Some(fails);
        assert!(d.shadows.frame(&mut d.r, &[a, b]).is_err());
        assert_eq!(d.r.fail_after, None, "the write was not tried");
        d.show(&[a, b], &format!("after write {fails} failed"));
    }
}

/// On a renderer that holds no images a shadow is left out, and that is no
/// error (design/022, "The fallback").
#[test]
fn no_images_no_shadows() {
    let mut d = desk();
    d.r.holds_images = false;
    for f in 0..2 {
        let nodes = [node(1), node(2)];
        let shown = d.shadows.frame(&mut d.r, &nodes).unwrap();
        assert_eq!(shown.items, [None, None], "frame {f}");
        assert!(shown.damage.iter().all(Rect::is_empty), "frame {f}");
    }
}

/// Whether a node's bounds, clip and opacity leave anything to see.
fn is_seen(n: &ShadowNode, size: SurfaceSize) -> bool {
    let Some(p) = Plan::new(&n.shadow, n.position, n.scale) else {
        return false;
    };
    let on = meet(meet(p.bounds, n.clip), Rect::of_surface(size));
    n.opacity > 0 && !on.is_empty()
}

/// Which nodes the effect crate has drawn: those that show anything, each
/// charged its image.
fn verdicts(nodes: &[ShadowNode], size: SurfaceSize, limits: &Limits) -> Vec<bool> {
    let seen = nodes.iter().filter(|n| is_seen(n, size));
    let entries: Vec<Entry> = seen
        .map(|n| {
            Entry::Shadow(ShadowEntry {
                node: n.node,
                within_size: true,
                charge: Charge {
                    images: plan(n).bytes(),
                    ..Charge::default()
                },
            })
        })
        .collect();
    let conditions = Conditions {
        image_item: true,
        omits_effects: false,
    };
    let display = [size.width, size.height];
    let decided = decide(SessionId(0), &entries, display, conditions, limits);
    let drawn = |n: &ShadowNode| decided.nodes.contains(&(n.node, Verdict::Drawn));
    nodes.iter().map(drawn).collect()
}

/// One display area of 100 × 100 pixels: 40,000 bytes.
const TIGHT: SurfaceSize = SurfaceSize::new(100, 100);

fn tight() -> (Desk, Limits) {
    let mut limits = Limits::DEFAULT;
    limits.display_areas = 1;
    (Desk::new(TIGHT, limits), limits)
}

/// A shadow of 104 × 114 texels, 11,856 bytes: three fit in [`TIGHT`].
fn large(id: u64) -> ShadowNode {
    let mut n = node(id);
    n.shadow.caster.size = [80.0, 90.0];
    n.position = [10.0 + id as f64, 5.0];
    assert_eq!(plan(&n).bytes(), 11_856);
    n
}

/// The front-most shadows that fit are drawn, one that does not is left out
/// with its pixels, and it is back when another goes; a hidden one takes
/// nothing from the others.
///
/// READING: section 1 charges an effect over its needed regions, which are
/// empty where nothing is visible; a shadow that shows nothing is charged
/// nothing here.
///
/// Catches: the back-most served first; a shadow left out by what happens
/// to be kept; a hidden shadow charged; a shadow left out without damage.
#[test]
fn an_allowance_leaves_out_the_back_most() {
    let (mut d, _) = tight();
    let mut nodes = [1, 2, 3, 4].map(large);
    let drawn = |d: &mut Desk, nodes: &[ShadowNode], what: &str| -> Vec<bool> {
        let shown = d.show(nodes, what);
        shown.items.iter().map(Option::is_some).collect()
    };
    let three = drawn(&mut d, &nodes[..3], "three");
    assert_eq!(three, [true; 3]);
    let four = drawn(&mut d, &nodes, "a fourth in front");
    assert_eq!(four, [false, true, true, true]);
    nodes[2].opacity = 0;
    let hidden = drawn(&mut d, &nodes, "the third hidden");
    assert_eq!(hidden, [true, true, false, true]);
    nodes[2].opacity = 255;
    let again = drawn(&mut d, &nodes, "and shown again");
    assert_eq!(again, [false, true, true, true]);
}

/// Images of shadows not drawn are held while the allowance has room, the
/// least recently drawn dropped first; those drawn stay.
///
/// Catches: an image dropped as soon as it is hidden; the latest dropped
/// first; images held without limit.
#[test]
fn hidden_images_are_held_while_there_is_room() {
    let (mut d, _) = tight();
    let ids = [1, 2, 3, 4];
    let only = |shown: u64| {
        ids.map(|id| {
            let mut n = large(id);
            n.opacity = if id == shown { 255 } else { 0 };
            n
        })
    };
    for id in [2, 1, 3] {
        assert_eq!(d.show(&only(id), "one at a time").made, [NodeId(id)]);
    }
    assert_eq!(d.shadows.bytes(), 3 * 11_856);
    d.show(&only(4), "the fourth");
    let held = ids.map(|id| d.shadows.kept(NodeId(id)).is_some());
    assert_eq!(held, [true, false, true, true]);
    assert_eq!(d.show(&only(1), "the first").made, []);
    assert_eq!(d.show(&only(2), "the second").made, [NodeId(2)]);
    let held = ids.map(|id| d.shadows.kept(NodeId(id)).is_some());
    assert_eq!(held, [true, true, false, true], "the third is the oldest");
}

/// A shadow too long for any image is left out though its bytes would fit,
/// and the rest is drawn.
///
/// Catches: `Error::ImageSize` given to the caller, or a frame lost to it.
#[test]
fn a_shadow_too_long_for_an_image_is_left_out() {
    let mut limits = Limits::DEFAULT;
    limits.display_areas = 1000;
    let mut d = Desk::new(SIZE, limits);
    let mut long = node(1);
    long.shadow.caster.size = [9000.0, 4.0];
    let nodes = [long, node(2)];
    let shown = d.show(&nodes, "a long one");
    assert!(shown.items[0].is_none() && shown.items[1].is_some());
    let shown = d.show(&nodes, "a long one, at rest");
    assert_eq!(shown.made, []);
    assert!(shown.damage.iter().all(Rect::is_empty));
}

/// P8 for shadows, over seeded sequences of every change, hiding, showing,
/// removal and return, under an allowance that is at times too small: each
/// frame, drawn by its damage from what is kept, is the frame drawn from
/// nothing; the frame with every image dropped first is it too, with all
/// made again; what is made is what no equal key was kept for, and what is
/// drawn is the effect crate's decision.
///
/// Catches: two changes at once of which one is lost; damage from the wrong
/// frame after a shadow was left out; an image dropped that is still named;
/// more made than needed.
#[test]
fn random_sequences_are_never_stale() {
    let mut left_out = 0;
    let mut kept_frames = 0;
    for seed in 0..6 {
        let mut random = Random(seed);
        let (mut d, limits) = tight();
        // At first more than fits: five of which three do.
        let mut all = [1, 2, 3, 4, 5].map(large);
        let mut present = [true; 5];
        for f in 0..60 {
            let what = format!("seed {seed}, frame {f}");
            for _ in 0..random.below(4) {
                let i = random.below(5) as usize;
                let n = &mut all[i];
                match random.below(12) {
                    0 | 1 => REMAKES[random.below(12) as usize].1(n),
                    2 | 3 => KEEPS[random.below(7) as usize].1(n),
                    4 => n.position = [random.from(-60.0, 90.0), random.from(-60.0, 90.0)],
                    5 => n.shadow.sigma = random.from(0.0, 14.0),
                    6 => {
                        n.shadow.caster.size = [random.from(20.0, 180.0), random.from(20.0, 150.0)];
                    }
                    7 => n.shadow.caster.radius = random.from(0.0, 40.0),
                    8 => n.scale = random.from(0.5, 1.5),
                    9 => n.opacity = [0, 128, 255][random.below(3) as usize],
                    10 => *n = large(n.node.0),
                    _ => present[i] = !present[i],
                }
            }
            let nodes: Vec<ShadowNode> = (0..5).filter(|i| present[*i]).map(|i| all[i]).collect();
            let drawn = verdicts(&nodes, TIGHT, &limits);
            let missing: Vec<NodeId> = nodes
                .iter()
                .zip(&drawn)
                .filter(|(n, drawn)| {
                    **drawn && d.shadows.kept(n.node).map(|k| k.key) != Some(plan(n).key)
                })
                .map(|(n, _)| n.node)
                .collect();
            let shown = d.show(&nodes, &what);
            let items: Vec<bool> = shown.items.iter().map(Option::is_some).collect();
            assert_eq!(items, drawn, "{what}: what is drawn");
            assert_eq!(shown.made, missing, "{what}: what is made");
            let seen = nodes.iter().filter(|n| is_seen(n, TIGHT)).count();
            left_out += seen - drawn.iter().filter(|d| **d).count();
            kept_frames += u32::from(missing.is_empty() && drawn.contains(&true));
            assert!(d.shadows.bytes() <= 40_000, "{what}: the allowance");
            let held: u64 =
                d.r.images
                    .values()
                    .map(|i| u64::from(i.width * i.height))
                    .sum();
            assert_eq!(held, d.shadows.bytes(), "{what}: the images held");

            if f % 7 == 3 {
                d.shadows.drop_images(&mut d.r).unwrap();
                assert!(d.r.images.is_empty(), "{what}");
                let shown = d.show(&nodes, &format!("{what}, dropped first"));
                let all = nodes.iter().zip(&drawn).filter(|(_, drawn)| **drawn);
                let all: Vec<NodeId> = all.map(|(n, _)| n.node).collect();
                assert_eq!(shown.made, all, "{what}, dropped first");
                assert!(shown.damage.iter().all(Rect::is_empty), "{what}");
            }
        }
    }
    println!("left out {left_out}, frames from kept images {kept_frames}");
    assert!(left_out > 20, "the allowance left out {left_out}");
    assert!(kept_frames > 20, "{kept_frames} frames from kept images");
}
