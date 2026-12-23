// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scene `cards` of the demo (design/022, step e5) without a window:
//! its name, what each card does, and [`Player`] on `cpu` and `simd`: a
//! frame drawn by its damage from what is kept is the frame drawn from
//! nothing (P8), and a frame makes only what its cards' motions ask for
//! (P3). How it looks is for the eye.

#![cfg(target_os = "macos")]

mod cards_common;

use std::collections::BTreeSet;

use cards_common::Spy;
use spinext_core::{Color, Rect, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_simd::SimdRenderer;
use spinext_timing::cards::play::Player;
use spinext_timing::cards::shadow::Plan;
use spinext_timing::cards::{Card, Cards, Motion};
use spinext_timing::demo::{HELP, parse_demo_args, scenes};

const SMALL: SurfaceSize = SurfaceSize::new(256, 256);
/// The sizes `--size` allows, its ends and its default.
const SIZES: [SurfaceSize; 4] = [
    SMALL,
    SurfaceSize::new(1280, 800),
    SurfaceSize::new(256, 2048),
    SurfaceSize::new(2048, 2048),
];

fn cards(scene: &Cards, f: u64) -> Vec<Card> {
    let mut out = Vec::new();
    scene.at(f, &mut out);
    out
}

fn plan(c: &Card) -> Plan {
    Plan::new(&c.shadow, c.position, c.scale).expect("a card has area")
}

/// `--scene cards` is accepted; it needs no file and has no key, and the
/// help tells of it. The scenes before it are as they were.
#[test]
fn the_cards_are_a_scene() {
    let args = ["--scene", "cards", "--size", "1920x1080"].map(String::from);
    let scene = parse_demo_args(&args).unwrap().scene;
    assert_eq!(scene.source, scenes::Source::Cards);
    assert!((1..=9).all(|k| scenes::by_key(k) != Some(scene)));
    assert!(HELP.contains("meadow|cards]") && HELP.contains("The scene cards"));
    let names: Vec<&str> = scenes::KEYED.iter().map(|s| s.name).collect();
    let all = [
        "glyph",
        "line",
        "paragraph",
        "tiger",
        "paris",
        "meadow",
        "cards",
    ];
    assert_eq!(names, all);
}

/// Every motion has a card; each card changes in the way its motion names,
/// and in no other; a slide is by whole pixels, a drift is not. A frame is
/// its number's alone, and the nodes are the same in each.
///
/// Catches: a card that changes twice, so that the free changes are hidden
/// behind one that is not; a motion that stands still; a state between
/// frames.
#[test]
fn each_card_changes_in_its_own_way() {
    for size in SIZES {
        let scene = Cards::new(size);
        assert_eq!(scene.size(), size);
        assert_eq!(scene.background().a, 255);
        let first = cards(&scene, 0);
        let have: Vec<Motion> = first.iter().map(|c| c.motion).collect();
        assert!(Motion::ALL.iter().all(|m| have.contains(m)), "{have:?}");
        let nodes: BTreeSet<_> = first.iter().map(|c| c.node).collect();
        assert_eq!(nodes.len(), first.len(), "a node a card");

        let mut changed = vec![false; first.len()];
        let mut fractions = vec![false; first.len()];
        // In an order that a state between frames does not survive.
        for f in (0..600).map(|i| i * 7 % 600) {
            let now = cards(&scene, f);
            assert_eq!(now, cards(&Cards::new(size), f), "frame {f}");
            assert_eq!(now.len(), first.len());
            for (i, (c, was)) in now.iter().zip(&first).enumerate() {
                let what = format!("{size:?} {:?} at {f}", c.motion);
                assert_eq!(c.shadow.caster, c.outline, "{what}");
                assert_eq!(c.color.a, 255, "{what}");
                assert!(c.scale > 0.0 && c.outline.size.iter().all(|s| *s > 0.0));
                // `was` with what the motion may change taken from `c`.
                let mut may = *was;
                match c.motion {
                    Motion::Rest => {}
                    Motion::Slide => {
                        may.position = c.position;
                        assert_eq!(plan(c).key, plan(was).key, "{what}: not whole pixels");
                    }
                    Motion::Drift => {
                        may.position = c.position;
                        fractions[i] |= plan(c).key != plan(was).key;
                    }
                    Motion::Resize => {
                        may.outline.size = c.outline.size;
                        may.shadow.caster = may.outline;
                    }
                    Motion::Round => {
                        may.outline.radius = c.outline.radius;
                        may.shadow.caster = may.outline;
                    }
                    Motion::Lift => {
                        may.shadow.sigma = c.shadow.sigma;
                        may.shadow.offset = c.shadow.offset;
                    }
                    Motion::Tint => {
                        may.shadow.color = c.shadow.color;
                        may.shadow_opacity = c.shadow_opacity;
                    }
                    Motion::Zoom => may.scale = c.scale,
                }
                assert_eq!(*c, may, "{what}");
                changed[i] |= c != was;
            }
        }
        for (i, c) in first.iter().enumerate() {
            assert_eq!(changed[i], c.motion != Motion::Rest, "{:?}", c.motion);
            assert_eq!(fractions[i], c.motion == Motion::Drift, "{:?}", c.motion);
        }
    }
}

/// Nothing jumps from a frame to the next over a minute, no card leaves
/// the surface, a slide goes partly out of it, and some cards overlap.
///
/// Catches: a way that does not close; a size laid out for one window.
#[test]
fn nothing_jumps() {
    for size in SIZES {
        let scene = Cards::new(size);
        let surface = Rect::of_surface(size);
        let rect = |c: &Card| {
            let [x, y] = c.position;
            let [w, h] = c.outline.size.map(|s| s * c.scale);
            [x, y, x + w, y + h]
        };
        let (mut out, mut overlap) = (false, false);
        let mut before = cards(&scene, 0);
        for f in 1..=7200 {
            let now = cards(&scene, f);
            for (c, was) in now.iter().zip(&before) {
                let what = format!("{size:?} {:?} at {f}", c.motion);
                let near = |a: f64, b: f64, by: f64| {
                    assert!((a - b).abs() <= by, "{what}: {b} to {a}");
                };
                for i in 0..2 {
                    near(c.position[i], was.position[i], 8.0);
                    near(c.outline.size[i], was.outline.size[i], 4.0);
                    near(c.shadow.offset[i], was.shadow.offset[i], 1.0);
                }
                near(c.outline.radius, was.outline.radius, 1.0);
                near(c.shadow.sigma, was.shadow.sigma, 1.0);
                near(c.scale, was.scale, 0.05);
                near(
                    f64::from(c.shadow_opacity),
                    f64::from(was.shadow_opacity),
                    8.0,
                );
                let bytes = |c: &Card| c.shadow.color.to_bytes().map(f64::from);
                for (a, b) in bytes(c).into_iter().zip(bytes(was)) {
                    near(a, b, 8.0);
                }
                let [x0, y0, x1, y1] = rect(c);
                let [w, h] = [surface.x1, surface.y1].map(f64::from);
                assert!(x0 < w && y0 < h && x1 > 0.0 && y1 > 0.0, "{what}: gone");
                out |= c.motion == Motion::Slide && (x0 < 0.0 || y0 < 0.0 || x1 > w || y1 > h);
            }
            overlap |= (1..now.len()).any(|i| {
                let [a0, b0, a1, b1] = rect(&now[i]);
                now[..i]
                    .iter()
                    .map(rect)
                    .any(|[x0, y0, x1, y1]| a0.max(x0) < a1.min(x1) && b0.max(y0) < b1.min(y1))
            });
            before = now;
        }
        assert!(out, "{size:?}: a slide partly out of the surface");
        assert!(overlap, "{size:?}: cards that overlap");
    }
}

/// Frame `f` by a player and a renderer that never drew another.
fn drawn_anew(r: &mut dyn Renderer, size: SurfaceSize, f: u64) -> Target {
    let mut player = Player::new(r, size).unwrap();
    let mut target = Target::filled(size, Color::new(1, 2, 3, 255));
    player.draw(r, f, TileSize::T16, &mut target).unwrap();
    player.close(r).unwrap();
    target
}

/// The frames the players below go through: one after another, some left
/// out as on a slow display, one again, and back in time.
const FRAMES: [u64; 20] = [
    0, 1, 2, 3, 4, 6, 8, 8, 10, 50, 51, 170, 171, 172, 400, 401, 90, 91, 0, 1,
];

/// P8 for the scene: each frame drawn by its damage alone, at the smallest
/// tile, onto the frames before, is the frame drawn from nothing, on `cpu`
/// and on `simd`, which agree; and so it is with every image dropped first.
///
/// Catches: a card's own damage missing; damage from frame f - 1 in place
/// of the last one drawn; a card's raster not made again.
#[test]
fn frames_from_what_is_kept() {
    let (mut cpu, mut simd) = (Spy::new(CpuRenderer::new()), SimdRenderer::new());
    let mut on_cpu = Player::new(&mut cpu, SMALL).unwrap();
    let mut on_simd = Player::new(&mut simd, SMALL).unwrap();
    let mut dropped = Player::new(&mut cpu, SMALL).unwrap();
    let mut targets = [0; 3].map(|_| Target::new(SMALL));
    for (i, f) in FRAMES.into_iter().enumerate() {
        let want = drawn_anew(&mut CpuRenderer::new(), SMALL, f);
        let [a, b, c] = &mut targets;
        on_cpu.draw(&mut cpu, f, TileSize::T4, a).unwrap();
        on_simd.draw(&mut simd, f, TileSize::T4, b).unwrap();
        dropped.drop_images(&mut cpu).unwrap();
        dropped.draw(&mut cpu, f, TileSize::T4, c).unwrap();
        let counts = dropped.counts();
        assert_eq!(counts.images_made, counts.shadows, "draw {i}, frame {f}");
        for (t, name) in targets.iter().zip(["cpu", "simd", "cpu, dropped"]) {
            assert!(
                t.as_bytes() == want.as_bytes(),
                "{name}: draw {i}, frame {f}"
            );
        }
    }
    let [zero, one] = [0, 1].map(|f| drawn_anew(&mut CpuRenderer::new(), SMALL, f));
    assert!(zero.as_bytes() != one.as_bytes(), "the frames move");
}

/// On a renderer that holds no images the cards are drawn without their
/// shadows, and each frame by its damage is still the whole frame.
///
/// Catches: a card's own damage left out, which elsewhere its shadow's
/// covers.
#[test]
fn cards_without_shadows() {
    let mut r = Spy::new(CpuRenderer::new());
    r.holds_images = false;
    let mut kept = Player::new(&mut r, SMALL).unwrap();
    let mut target = Target::new(SMALL);
    for (i, f) in FRAMES.into_iter().enumerate() {
        let mut other = Spy::new(CpuRenderer::new());
        other.holds_images = false;
        let want = drawn_anew(&mut other, SMALL, f);
        kept.draw(&mut r, f, TileSize::T4, &mut target).unwrap();
        assert_eq!(kept.counts().shadows, 0);
        assert!(target.as_bytes() == want.as_bytes(), "draw {i}, frame {f}");
    }
}

/// The cards of `player` whose motion is one of `of`.
fn count(player: &Player, of: &[Motion]) -> u64 {
    let all = cards(player.cards(), 0);
    all.iter().filter(|c| of.contains(&c.motion)).count() as u64
}

/// P3 for the scene: from a frame to the next, an image is made only for a
/// card that drifts, grows, rounds, lifts or zooms, and a raster only for
/// one of those but the lift; the other cards go on with the same image.
/// Every card's shadow is drawn, at each size `--size` allows.
///
/// Catches: a shadow made again a frame; a raster made again for a slide;
/// a scene that passes its own allowance.
#[test]
fn a_frame_makes_what_its_motions_ask() {
    use Motion::{Drift, Lift, Resize, Rest, Round, Slide, Tint, Zoom};
    let mut r = Spy::new(CpuRenderer::new());
    let mut player = Player::new(&mut r, SMALL).unwrap();
    let images = count(&player, &[Drift, Resize, Round, Lift, Zoom]);
    let rasters = count(&player, &[Drift, Resize, Round, Zoom]);
    let still: Vec<_> = cards(player.cards(), 0)
        .into_iter()
        .filter(|c| [Rest, Slide, Tint].contains(&c.motion))
        .map(|c| c.node)
        .collect();
    let held = |p: &Player| {
        let of = still.iter().map(|n| p.shadows().kept(*n).expect("kept"));
        of.collect::<Vec<_>>()
    };
    player.build(&mut r, 0).unwrap();
    player.release(&mut r).unwrap();
    let c = player.counts();
    let all = cards(player.cards(), 0).len() as u64;
    assert_eq!((c.cards, c.shadows, c.images_made), (all, all, all));
    let first = held(&player);
    for f in 1..300 {
        let log = r.log;
        player.build(&mut r, f).unwrap();
        player.release(&mut r).unwrap();
        let c = player.counts();
        assert_eq!((c.cards, c.shadows), (all, all), "frame {f}");
        assert!(c.images_made <= images, "frame {f}: {c:?}");
        assert!(c.rasters_made <= rasters, "frame {f}: {c:?}");
        assert_eq!(r.log.written - log.written, c.images_made, "frame {f}");
        assert_eq!(
            r.log.rasterized - log.rasterized,
            c.rasters_made,
            "frame {f}"
        );
        assert_eq!(held(&player), first, "frame {f}");
        assert_eq!(c.image_bytes, player.shadows().bytes(), "frame {f}");
        assert!(r.images.len() as u64 <= all, "frame {f}: images held");
    }
    for size in SIZES {
        let mut r = Spy::new(CpuRenderer::new());
        let mut player = Player::new(&mut r, size).unwrap();
        for f in [0, 77, 301] {
            player.build(&mut r, f).unwrap();
            player.release(&mut r).unwrap();
            assert_eq!(player.counts().shadows, all, "{size:?}, frame {f}");
        }
    }
}

/// The same frame again makes nothing and damages nothing; after
/// [`Player::redraw`] it is damaged whole and makes nothing. Dropping the
/// images changes the damage of no frame.
///
/// Catches: a frame that is paused drawn whole at every update; a change of
/// the tile size that makes everything again.
#[test]
fn a_frame_again_does_nothing() {
    let mut r = Spy::new(CpuRenderer::new());
    let mut player = Player::new(&mut r, SMALL).unwrap();
    let whole = vec![Rect::of_surface(SMALL)];
    for f in [5, 6] {
        let frame = player.build(&mut r, f).unwrap();
        assert_eq!(frame.damage == whole, f == 5, "the first is whole");
        player.release(&mut r).unwrap();
    }
    let log = r.log;
    let again = player.build(&mut r, 6).unwrap();
    assert!(
        again.damage.iter().all(Rect::is_empty),
        "{:?}",
        again.damage
    );
    player.release(&mut r).unwrap();
    player.redraw();
    assert_eq!(player.build(&mut r, 6).unwrap().damage, whole);
    player.release(&mut r).unwrap();
    assert_eq!(r.log, log);

    player.drop_images(&mut r).unwrap();
    let again = player.build(&mut r, 6).unwrap();
    assert!(
        again.damage.iter().all(Rect::is_empty),
        "{:?}",
        again.damage
    );
    assert_eq!(
        player.frame().instances.len(),
        2 * cards(player.cards(), 6).len()
    );
    player.release(&mut r).unwrap();
}

/// What is closed holds nothing on the renderer, whenever it is closed.
///
/// Catches: a leak at a switch of the scene.
#[test]
fn a_closed_player_holds_nothing() {
    for frames in [0, 1, 9] {
        let mut r = Spy::new(CpuRenderer::new());
        let mut player = Player::new(&mut r, SMALL).unwrap();
        for f in 0..frames {
            player.build(&mut r, 5 * f).unwrap();
            if f + 1 < frames {
                player.release(&mut r).unwrap();
            }
        }
        player.close(&mut r).unwrap();
        assert!(
            r.images.is_empty() && r.rasters.is_empty(),
            "after {frames}"
        );
    }
}
