// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scene `cards` with its blurred panel, and its shadows' images by the
//! effect crate's passes (design/022, step e6), on `cpu`, `simd` and, with
//! `SPINEXT_REQUIRE_METAL=1`, `metal`. macOS only, as the scene is. Run in
//! release.

#![cfg(target_os = "macos")]

use shapeland_effects::{Conditions, Entry, Limits, NodeId, SessionId, decide, working_level};
use spinext_core::{
    Color, Error, Fill, FillRule, Frame, ImageDesc, ImageKind, Instance, Paint, Path, Rect,
    Renderer, SurfaceSize, Target, TexelRect, TileSize, Transform, prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_effects::{CpuPasses, MetalPasses, PassLog, Passes};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::ImageHooks;
use spinext_simd::SimdRenderer;
use spinext_timing::cards::Cards;
use spinext_timing::cards::panel::{PERIOD, Panel};
use spinext_timing::cards::play::Player;
use spinext_timing::cards::shadow::{Key, RoundRect, ShadowNode, Shadows, ShapeShadow};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const SIZE: SurfaceSize = SurfaceSize::new(400, 300);

fn metal(test: &str) -> Option<(MetalRenderer, MetalPasses)> {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {test}: set {REQUIRE_VAR}=1 to run it");
        return None;
    }
    let mut r = MetalRenderer::new().expect("a Metal device");
    let passes = MetalPasses::new(&mut r).expect("the kernels compile");
    Some((r, passes))
}

/// The ways a panel differs from the frame before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Change {
    Rest,
    Move,
    Fade,
    /// Sigma, with m as it was.
    Sigma,
    /// Sigma, with another m.
    Scale,
    Content,
}

fn changes(a: &Panel, b: &Panel) -> Vec<Change> {
    let mut all = Vec::new();
    if a.origin != b.origin {
        all.push(Change::Move);
    }
    if a.opacity != b.opacity {
        all.push(Change::Fade);
    }
    if a.sigma != b.sigma {
        let same = working_level(a.sigma) == working_level(b.sigma);
        all.push(if same { Change::Sigma } else { Change::Scale });
    }
    if a.shapes != b.shapes {
        all.push(Change::Content);
    }
    if all.is_empty() {
        all.push(Change::Rest);
    }
    all
}

/// The panel changes in at most one way a frame, in each way in a period,
/// without a jump, and is always there, at every size the demo may have.
///
/// Choices: a jump is a move of over 24 pixels, a fade of over 12 of 255 or
/// a sigma that changes by over a tenth of itself and a pixel; the period's
/// end is a frame like any other. The clip may not change: it is one of the
/// ways that only the tests of `spinext-effects` show.
///
/// Catches: a panel that shows a miss in every frame; one that never
/// changes m; one whose node is a card's.
#[test]
fn the_panel_changes_one_way_at_a_time() {
    for (w, h) in [(256, 256), (400, 300), (1280, 800), (2560, 1600)] {
        let cards = Cards::new(SurfaceSize::new(w, h));
        let mut all = Vec::new();
        cards.at(0, &mut all);
        let mut met = std::collections::BTreeMap::new();
        let mut last = cards.panel(PERIOD - 1);
        assert!(all.iter().all(|card| card.node != last.node));
        for f in 0..PERIOD {
            let what = format!("{w} by {h}, frame {f}");
            let now = cards.panel(f);
            let ways = changes(&last, &now);
            assert_eq!(ways.len(), 1, "{what}: {ways:?}");
            *met.entry(ways[0]).or_insert(0) += 1;
            let by = [0, 1].map(|i| now.origin[i].abs_diff(last.origin[i]));
            assert!(by[0].max(by[1]) <= 24, "{what}: {by:?} pixels");
            assert!(now.opacity.abs_diff(last.opacity) <= 12, "{what}");
            let sigma = (now.sigma - last.sigma).abs();
            assert!(sigma <= 1.0 + 0.1 * last.sigma, "{what}: sigma by {sigma}");
            assert!(now.opacity > 0 && now.sigma >= 1.0, "{what}");
            assert_eq!((now.node, now.clip), (last.node, last.clip), "{what}");
            assert_eq!(now.shapes.len(), last.shapes.len(), "{what}");
            let on_surface = |s: &spinext_timing::cards::panel::Shape| {
                let [x, y] = [0, 1].map(|i| now.origin[i] + s.at[i]);
                let [sw, sh] = s.outline.size.map(|v| v as i32);
                x < w as i32 && y < h as i32 && x + sw > 0 && y + sh > 0
            };
            assert!(now.shapes.iter().any(on_surface), "{what}: off the surface");
            last = now;
        }
        assert_eq!(met.len(), 6, "{w} by {h}: every way is met: {met:?}");
        assert!(met[&Change::Rest] >= 60, "{w} by {h}: {met:?}");
        assert!(met[&Change::Content] <= PERIOD / 4, "now and then: {met:?}");
    }
    assert_eq!(
        Cards::new(SIZE).panel(7),
        Cards::new(SIZE).panel(PERIOD + 7)
    );
}

/// Two frames of each way the panel changes in, each with the frame before
/// it, in order.
fn samples() -> Vec<(u64, Change)> {
    let cards = Cards::new(SIZE);
    let mut frames = vec![(0, Change::Rest)];
    let mut met = std::collections::BTreeMap::<Change, u64>::new();
    for f in 1..PERIOD {
        let way = changes(&cards.panel(f - 1), &cards.panel(f))[0];
        let met = met.entry(way).or_insert(0);
        // The first and the 20th, not neighbours.
        *met += 1;
        if *met == 1 || *met == 20 {
            frames.extend([(f - 1, Change::Rest), (f, way)]);
        }
    }
    frames
}

/// P8 for the whole scene: each frame drawn by its damage from what is kept
/// equals the same frame of a player that lets go of all before it; and
/// what the panel cost is what its change is (P1, P2).
fn plays(with: impl FnOnce(&mut dyn FnMut(&mut dyn Passes))) {
    let samples = samples();
    with(&mut |on| {
        let mut kept = Player::with_panel(on, SIZE).unwrap();
        let mut anew = Player::with_panel(on, SIZE).unwrap();
        let (mut target, mut whole) = (Target::new(SIZE), Target::new(SIZE));
        let mut last = None;
        for (f, way) in &samples {
            let start = on.log();
            let frame = kept.build_on(on, *f).unwrap().clone();
            let log = on.log().since(&start);
            render(on, &frame, &mut target);
            kept.release(on.renderer()).unwrap();
            // Only a step of one frame is the one way it changes in.
            if last == f.checked_sub(1) && last.is_some() {
                let blur = (log.fragment_renders, log.halvings + log.blurs > 0);
                let want = match way {
                    Change::Rest | Change::Move | Change::Fade => (0, false),
                    Change::Content => (1, true),
                    // A larger sigma may lack a strip of the input.
                    Change::Sigma | Change::Scale => (blur.0.min(1), true),
                };
                assert_eq!(blur, want, "frame {f}, {way:?}: {log:?}");
            }
            assert!(log.shadow_passes <= 1, "frame {f}: {log:?}");

            anew.drop_kept_on(on).unwrap();
            anew.redraw();
            let frame = anew.build_on(on, *f).unwrap().clone();
            render(on, &frame, &mut whole);
            anew.release(on.renderer()).unwrap();
            assert!(target.as_bytes() == whole.as_bytes(), "frame {f}, {way:?}");
            last = Some(*f);
        }
        kept.close_on(on).unwrap();
        anew.close_on(on).unwrap();
    });
}

/// `Renderer::render` at the smallest tile.
fn render(on: &mut dyn Passes, frame: &Frame, target: &mut Target) {
    on.renderer().render(frame, TileSize::T4, target).unwrap();
}

/// The scene on `cpu` and `simd`.
///
/// Catches: the panel's damage left out where a card's covers it; the
/// panel under a card; the panel made anew because a card changed.
#[test]
fn the_scene_plays_with_its_panel() {
    let mut renderers: [Box<dyn Renderer>; 2] =
        [Box::new(CpuRenderer::new()), Box::new(SimdRenderer::new())];
    for r in &mut renderers {
        let mut passes = CpuPasses::new();
        plays(|f| f(&mut passes.on(&mut **r)));
    }
}

/// The scene on `metal`, its shadows' images and the panel by the GPU.
///
/// Catches: as above, on the GPU's images.
#[test]
fn gpu_the_scene_plays_with_its_panel() {
    let Some((mut r, mut passes)) = metal("gpu_the_scene_plays_with_its_panel") else {
        return;
    };
    plays(|f| f(&mut passes.on(&mut r)));
}

/// Frames issued one behind the other without a wait end in the last one's
/// pixels: images are computed, replaced and released while frames that
/// draw them are in flight.
///
/// Catches: a pass that writes an image before a frame that shows it as it
/// was has read it; scratch or a job table used again too soon.
#[test]
fn gpu_frames_in_flight_with_the_panel() {
    let Some((mut r, mut passes)) = metal("gpu_frames_in_flight_with_the_panel") else {
        return;
    };
    let mut player = Player::with_panel(&mut passes.on(&mut r), SIZE).unwrap();
    let mut anew = Player::with_panel(&mut passes.on(&mut r), SIZE).unwrap();
    for (from, way) in samples().into_iter().filter(|(_, w)| *w != Change::Rest) {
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
        assert!(pixels == whole.as_bytes(), "frame {f}, {way:?}");
    }
    let on = &mut passes.on(&mut r);
    player.close_on(on).unwrap();
    anew.close_on(on).unwrap();
}

/// The surface's box.
fn cover(size: SurfaceSize) -> Fill {
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let mut path = Path::new();
    path.move_to(0.0, 0.0)
        .line_to(w, 0.0)
        .line_to(w, h)
        .line_to(0.0, h)
        .close();
    Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    }
}

/// The CPU form's shadow is step e5's to the byte: the image a key's job
/// makes is `Key::coverage`, corners sharp and round, sigma small and
/// large, places at fractions.
///
/// Catches: the enlargement's part taken off sigma twice or not at all; a
/// second closed form that drifts from the first.
#[test]
fn the_reference_shadow_is_the_one_there_was() -> Result<(), Error> {
    let keys = [
        ([60.0, 40.0], 8.0, 4.0, [64, 128]),
        ([60.5, 40.25], 0.0, 9.0, [0, 255]),
        ([90.0, 30.0], 15.0, 0.3, [1, 0]),
        ([200.0, 150.0], 22.0, 26.0, [200, 7]),
        ([0.5, 80.0], 0.25, 5.0, [3, 3]),
    ];
    let mut r = CpuRenderer::new();
    let mut passes = CpuPasses::new();
    for (size, radius, sigma, fraction) in keys {
        let key = Key {
            size,
            radius,
            sigma,
            fraction,
        };
        let [width, height] = key.image_size();
        let desc = ImageDesc {
            width,
            height,
            kind: ImageKind::Coverage,
        };
        let image = r.create_image(desc)?;
        passes.on(&mut r).shadows(&[key.job(image)])?;
        // White through the image over black is the image.
        let surface = SurfaceSize::new(width, height);
        let raster = r.rasterize(&prepare(&cover(surface))?)?;
        let mut frame = Frame::new(surface, Color::new(0, 0, 0, 255));
        frame.instances.push(Instance {
            raster,
            dx: 0,
            dy: 0,
            color: Color::WHITE,
            opacity: 255,
            clip: Rect::of_surface(surface),
            group: 0,
        });
        frame.paints.push(Paint {
            instance: 0,
            image,
            source: TexelRect::of_image(desc),
            ax: 0,
            ay: 0,
            m: 0,
            opaque: false,
        });
        let mut target = Target::new(surface);
        r.render(&frame, TileSize::T16, &mut target)?;
        let got: Vec<u8> = target
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[0])
            .collect();
        assert!(got == key.coverage(), "{key:?}");
        passes.on(&mut r).release_image(image)?;
        r.release(raster)?;
    }
    Ok(())
}

/// P3 on `metal`: 1, 5 and 40 shadows remade in a frame are one pass and
/// one dispatch on the GPU, and no texel of them is written by the CPU;
/// free changes are none.
///
/// Catches: a pass or a command buffer a shadow; an image computed on the
/// CPU and uploaded.
#[test]
fn gpu_shadows_are_one_pass() {
    let Some((mut r, mut passes)) = metal("gpu_shadows_are_one_pass") else {
        return;
    };
    for n in [1u64, 5, 40] {
        let mut shadows = Shadows::new(SIZE, Limits::DEFAULT);
        let node = |i: u64| ShadowNode {
            node: NodeId(i),
            shadow: ShapeShadow {
                caster: RoundRect {
                    size: [60.0, 40.0],
                    radius: 8.0,
                },
                offset: [0.0, 6.0],
                sigma: 4.0,
                color: Color::new(0, 0, 0, 160),
            },
            position: [(37 * i % 300) as f64 + 0.25, (23 * i % 220) as f64 + 0.5],
            scale: 1.0,
            opacity: 255,
            clip: Rect::of_surface(SIZE),
        };
        let mut nodes: Vec<ShadowNode> = (0..n).map(node).collect();
        for f in 0..8 {
            for s in &mut nodes {
                match f % 4 {
                    0 => s.shadow.sigma += 0.5,
                    1 => s.opacity -= 9,
                    2 => s.position[0] += 3.0,
                    _ => {}
                }
            }
            let entries: Vec<Entry> = nodes.iter().filter_map(|s| shadows.entry(s)).collect();
            assert_eq!(entries.len(), nodes.len());
            let conditions = Conditions {
                image_item: true,
                omits_effects: false,
            };
            let mut limits = Limits::DEFAULT;
            limits.display_areas = 100;
            let display = [SIZE.width, SIZE.height];
            let decisions = decide(SessionId(0), &entries, display, conditions, &limits);
            let (before, start) = (r.image_log(), passes.on(&mut r).log());
            let on = &mut passes.on(&mut r);
            let shown = shadows.frame_on(on, &nodes, &decisions, u64::MAX).unwrap();
            assert!(shown.items.iter().all(Option::is_some), "{n}, frame {f}");
            let log = on.log().since(&start);
            let after = r.image_log();
            let remade = f % 4 == 0;
            let want = PassLog {
                shadow_passes: u64::from(remade),
                dispatches: u64::from(remade),
                scratch_bytes: log.scratch_bytes,
                ..PassLog::default()
            };
            assert_eq!(log, want, "{n} shadows, frame {f}");
            assert_eq!(shown.made.len() as u64, if remade { n } else { 0 });
            let writes = after.staged + after.in_place - before.staged - before.in_place;
            assert_eq!(writes, 0, "{n} shadows, frame {f}: written by the CPU");
        }
        shadows.drop_images_on(&mut passes.on(&mut r)).unwrap();
    }
}
