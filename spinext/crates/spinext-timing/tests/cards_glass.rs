// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scene `cards` with its blurred panel and one glass panel over both
//! (design/022, section 6, step e8), on `cpu`, `simd` and, with
//! `SPINEXT_REQUIRE_METAL=1`, `metal`. macOS only, as the scene is. Run in
//! release. Ignored until e8.

#![cfg(target_os = "macos")]

use shapeland_effects::{Limits, working_level};
use spinext_core::{Frame, Rect, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_effects::{CpuPasses, MetalPasses, Passes};
use spinext_metal::renderer::MetalRenderer;
use spinext_simd::SimdRenderer;
use spinext_timing::cards::Cards;
use spinext_timing::cards::glass::Glass;
use spinext_timing::cards::panel::PERIOD;
use spinext_timing::cards::play::Player;

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const SIZE: SurfaceSize = SurfaceSize::new(400, 300);

/// Frames about which three in a row are played: spread over a period, with
/// rests, moves, a fade and other sigmas of the blurred panel beneath.
const SAMPLES: [u64; 9] = [0, 60, 130, 300, 450, 600, 760, 900, 1100];

fn metal(test: &str) -> Option<(MetalRenderer, MetalPasses)> {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {test}: set {REQUIRE_VAR}=1 to run it");
        return None;
    }
    let mut r = MetalRenderer::new().expect("a Metal device");
    let passes = MetalPasses::new(&mut r).expect("the kernels compile");
    Some((r, passes))
}

/// The pixels the panel may touch on the surface.
fn region(glass: &Glass, size: SurfaceSize) -> Rect {
    let [x, y] = glass.origin;
    let [w, h] = glass.outline.size.map(|v| v.ceil() as i32);
    let r = Rect::new(x, y, x + w, y + h);
    let s = Rect::of_surface(size);
    Rect::new(
        r.x0.max(s.x0).max(glass.clip.x0),
        r.y0.max(s.y0).max(glass.clip.y0),
        r.x1.min(s.x1).min(glass.clip.x1),
        r.y1.min(s.y1).min(glass.clip.y1),
    )
}

/// The panel is one that shows something, at every size the demo may have:
/// always on the surface, over a card, with a sigma, still in most frames,
/// without a jump, and with a node of its own; and with a see-through shape
/// over all of it, so that its content stays legible over a sharp backdrop.
///
/// Choices: a jump is a move of over 24 pixels, as for the blurred panel;
/// "most" is over half; the period is the blurred panel's.
///
/// Catches: a panel off the surface or over the bare desk; one that moves in
/// every frame, so that a hit is never on screen; a fallback that shows bare
/// text over sharp content.
#[test]
fn the_glass_is_there_and_mostly_still() {
    for (w, h) in [(256, 256), (400, 300), (1280, 800), (2560, 1600)] {
        let size = SurfaceSize::new(w, h);
        let cards = Cards::new(size);
        let mut all = Vec::new();
        let mut last = cards.glass(PERIOD - 1);
        let mut still = 0;
        for f in 0..PERIOD {
            let what = format!("{w} by {h}, frame {f}");
            let now = cards.glass(f);
            cards.at(f, &mut all);
            assert_ne!(now.node, cards.panel(f).node, "{what}");
            assert!(all.iter().all(|card| card.node != now.node), "{what}");
            assert_eq!(now.node, last.node, "{what}");
            assert!(now.opacity > 0 && now.sigma >= 1.0, "{what}");
            let r = region(&now, size);
            assert!(!r.is_empty(), "{what}: off the surface");
            let over = all.iter().any(|card| {
                let [x, y] = card.position;
                let [cw, ch] = card.outline.size.map(|v| v * card.scale);
                x < f64::from(r.x1)
                    && f64::from(r.x0) < x + cw
                    && y < f64::from(r.y1)
                    && f64::from(r.y0) < y + ch
            });
            assert!(over, "{what}: over no card");
            let tints = |s: &spinext_timing::cards::panel::Shape| {
                let covers = s.at[0] <= 0
                    && s.at[1] <= 0
                    && (0..2)
                        .all(|i| f64::from(s.at[i]) + s.outline.size[i] >= now.outline.size[i]);
                covers && (1..255).contains(&s.color.a)
            };
            assert!(now.shapes.iter().any(tints), "{what}: nothing tints it");
            assert_eq!(now.shapes.len(), last.shapes.len(), "{what}");
            let by = [0, 1].map(|i| now.origin[i].abs_diff(last.origin[i]));
            assert!(by[0].max(by[1]) <= 24, "{what}: {by:?} pixels");
            still += u64::from(now == last);
            last = now;
        }
        assert!(2 * still > PERIOD, "{w} by {h}: still in {still} frames");
    }
}

/// P8 for the whole scene: each frame drawn by its damage from what is kept
/// equals the same frame of a player that lets go of all before it. The same
/// frame built again makes nothing and damages nothing. What a frame makes is
/// at most one miss of the blurred panel and one of the glass (P1), and all
/// that is held is within the display's allowance.
///
/// Choice: the two panels are both in the scene, so that the glass is over an
/// effect as well as over cards and their shadows.
///
/// Catches: a card's, a shadow's or the blurred panel's damage not told to
/// the glass; the glass under a card; a second render a card; a backdrop
/// whose bytes are left out of the one allowance.
fn plays(with: impl FnOnce(&mut dyn FnMut(&mut dyn Passes))) {
    with(&mut |on| {
        let mut kept = Player::with_glass(on, SIZE).unwrap();
        let mut anew = Player::with_glass(on, SIZE).unwrap();
        let (mut target, mut whole) = (Target::new(SIZE), Target::new(SIZE));
        let mut remade = 0;
        for f in SAMPLES.into_iter().flat_map(|f| f..f + 3) {
            let start = on.log();
            let frame = kept.build_on(on, f).unwrap().clone();
            let log = on.log().since(&start);
            render(on, &frame, &mut target);
            kept.release(on.renderer()).unwrap();
            let cards = kept.cards();
            let (panel, glass) = (cards.panel(f), cards.glass(f));
            let levels = [panel.sigma, glass.sigma].map(|s| u64::from(working_level(s)));
            assert!(log.fragment_renders <= 2, "frame {f}: {log:?}");
            assert!(log.blurs <= 4, "frame {f}: {log:?}");
            assert!(log.halvings <= levels[0] + levels[1], "frame {f}: {log:?}");
            assert!(log.shadow_passes <= 1, "frame {f}: {log:?}");
            remade += u32::from(log.fragment_renders > 0);

            let held = kept.backdrops().unwrap().held(glass.node);
            assert!(held.output.is_some(), "frame {f}: the glass is blurred");
            let backdrop = kept.backdrops().unwrap().bytes();
            let blur = kept.blurs().unwrap().bytes();
            let bytes = backdrop + blur + kept.shadows().bytes() + log.scratch_bytes;
            let display = 4 * u64::from(SIZE.width) * u64::from(SIZE.height);
            let allowance = u64::from(Limits::DEFAULT.display_areas) * display;
            assert!(bytes <= allowance, "frame {f}: {bytes} of {allowance}");

            let start = on.log();
            let again = kept.build_on(on, f).unwrap();
            assert_eq!(again.damage, [], "frame {f} again");
            let log = on.log().since(&start);
            assert_eq!((log.passes(), log.copies), (0, 0), "frame {f} again");
            kept.release(on.renderer()).unwrap();

            anew.drop_kept_on(on).unwrap();
            anew.redraw();
            let frame = anew.build_on(on, f).unwrap().clone();
            render(on, &frame, &mut whole);
            anew.release(on.renderer()).unwrap();
            assert!(target.as_bytes() == whole.as_bytes(), "frame {f}");
        }
        assert!(remade > 0, "something moves beneath the glass");
        kept.close_on(on).unwrap();
        anew.close_on(on).unwrap();
    });
}

/// `Renderer::render` at the smallest tile.
fn render(on: &mut dyn Passes, frame: &Frame, target: &mut Target) {
    on.renderer().render(frame, TileSize::T4, target).unwrap();
}

/// The scene on `cpu` and `simd`.
#[test]
fn the_scene_plays_with_its_glass() {
    let mut renderers: [Box<dyn Renderer>; 2] =
        [Box::new(CpuRenderer::new()), Box::new(SimdRenderer::new())];
    for r in &mut renderers {
        let mut passes = CpuPasses::new();
        plays(|f| f(&mut passes.on(&mut **r)));
    }
}

/// The scene on `metal`.
#[test]
fn gpu_the_scene_plays_with_its_glass() {
    let Some((mut r, mut passes)) = metal("gpu_the_scene_plays_with_its_glass") else {
        return;
    };
    plays(|f| f(&mut passes.on(&mut r)));
}

/// Frames issued one behind the other without a wait end in the last one's
/// pixels: the second render draws images of effects beneath it, which the
/// next frame computes again while this one is in flight.
///
/// Catches: a level written before a frame, or a second render, that reads
/// it as it was is done.
#[test]
fn gpu_frames_in_flight_with_the_glass() {
    let Some((mut r, mut passes)) = metal("gpu_frames_in_flight_with_the_glass") else {
        return;
    };
    let mut player = Player::with_glass(&mut passes.on(&mut r), SIZE).unwrap();
    let mut anew = Player::with_glass(&mut passes.on(&mut r), SIZE).unwrap();
    for from in SAMPLES {
        let mut last = None;
        for f in from..from + 8 {
            let on = &mut passes.on(&mut r);
            let frame = player.build_on(on, f).unwrap();
            let token = r.render_in_place(frame, TileSize::T16, &frame.damage);
            last = Some((f, token.unwrap()));
            player.release(&mut r).unwrap();
        }
        let (f, token) = last.unwrap();
        let pixels = token.pixels();
        let on = &mut passes.on(&mut r);
        anew.drop_kept_on(on).unwrap();
        anew.redraw();
        let frame = anew.build_on(on, f).unwrap().clone();
        let mut whole = Target::new(SIZE);
        render(on, &frame, &mut whole);
        anew.release(&mut r).unwrap();
        assert!(pixels == whole.as_bytes(), "frame {f}");
    }
    let on = &mut passes.on(&mut r);
    player.close_on(on).unwrap();
    anew.close_on(on).unwrap();
}
