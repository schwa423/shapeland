// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Headless GPU integration tests (design/002, "Headless tests and goldens").
//!
//! These need a real adapter; on GPU-less machines (CI) they skip loudly.
//! The central assertion is the design's oracle: an N-frame incremental run
//! (blit-forward + damage-region renders) must end byte-identical to a
//! single fresh full render of the final frame's scene.

use shapeland_render::damage::{Damage, PixelRect};
use shapeland_render::frameloop::FrameLoop;
use shapeland_render::{Color, Engine, GpuError, Item, SceneSpec, Shape, pixels_match};

const W: u32 = 320;
const H: u32 = 240;

/// A headless engine, or `None` (loudly) when the machine has no GPU.
fn engine() -> Option<Engine> {
    match Engine::headless(W, H) {
        Ok(e) => Some(e),
        Err(GpuError::NoAdapter) => {
            eprintln!("SKIPPED: no usable GPU adapter; GPU integration test not run");
            None
        }
        Err(e) => panic!("GPU setup failed for a reason other than a missing adapter: {e}"),
    }
}

/// Padding around a shape's bbox when deriving damage: antialiased coverage
/// can bleed a fraction of a pixel past the geometric edge.
const PAD: f64 = 2.0;

/// The scripted test animation: a circle and a rect on known paths, so each
/// frame's damage is known a priori (M1 hardcodes damage; design/002).
struct Anim {
    frame: u32,
}

impl Anim {
    fn circle_at(frame: u32) -> (f64, f64, f64) {
        let t = f64::from(frame);
        (60.0 + 3.1 * t, 80.0 + 1.7 * t, 24.0)
    }

    fn rect_at(frame: u32) -> (f64, f64, f64, f64) {
        let t = f64::from(frame);
        let x0 = 200.0 - 2.3 * t;
        let y0 = 40.0 + 2.9 * t;
        (x0, y0, x0 + 50.0, y0 + 34.0)
    }

    fn scene(frame: u32) -> SceneSpec {
        let (cx, cy, r) = Self::circle_at(frame);
        let (x0, y0, x1, y1) = Self::rect_at(frame);
        SceneSpec {
            background: Color::rgb(0.08, 0.10, 0.13),
            items: vec![
                Item {
                    shape: Shape::Rect { x0, y0, x1, y1 },
                    color: Color::rgb(0.94, 0.53, 0.24),
                },
                Item {
                    shape: Shape::Circle { cx, cy, radius: r },
                    color: Color {
                        r: 0.2,
                        g: 0.8,
                        b: 0.4,
                        a: 0.7,
                    },
                },
            ],
        }
    }

    fn circle_bbox(frame: u32) -> PixelRect {
        let (cx, cy, r) = Self::circle_at(frame);
        rect_of(cx - r, cy - r, cx + r, cy + r)
    }

    fn rect_bbox(frame: u32) -> PixelRect {
        let (x0, y0, x1, y1) = Self::rect_at(frame);
        rect_of(x0, y0, x1, y1)
    }

    /// Damage for `frame`: each moving shape's old bbox ∪ new bbox.
    fn damage(frame: u32) -> Damage {
        let mut d = Damage::EMPTY;
        if frame == 0 {
            return Damage::Full;
        }
        d.add(Self::circle_bbox(frame - 1).union(Self::circle_bbox(frame)));
        d.add(Self::rect_bbox(frame - 1).union(Self::rect_bbox(frame)));
        d
    }

    fn next(&mut self) -> (SceneSpec, Damage) {
        let f = self.frame;
        self.frame += 1;
        (Self::scene(f), Self::damage(f))
    }
}

fn rect_of(x0: f64, y0: f64, x1: f64, y1: f64) -> PixelRect {
    PixelRect::new(
        (x0 - PAD).floor() as i32,
        (y0 - PAD).floor() as i32,
        (x1 + PAD).ceil() as i32,
        (y1 + PAD).ceil() as i32,
    )
}

/// N incremental frames, blit-identity checked every frame, then the final
/// image must equal a fresh engine's single full render of the same scene.
#[test]
fn incremental_run_matches_full_render_oracle() {
    let Some(mut incremental) = engine() else {
        return;
    };
    incremental.set_check_blits(true);
    let mut fl = FrameLoop::<2>::new();
    let mut anim = Anim { frame: 0 };
    const FRAMES: u32 = 30;
    let mut last = None;
    for _ in 0..FRAMES {
        let (scene, damage) = anim.next();
        last = Some(incremental.run_frame(&mut fl, &scene, damage));
    }
    let incremental_result = incremental.read_image(last.expect("frames ran").current);

    let Some(mut fresh) = engine() else {
        unreachable!("adapter vanished between engines");
    };
    let mut fresh_fl = FrameLoop::<2>::new();
    let report = fresh.run_frame(&mut fresh_fl, &Anim::scene(FRAMES - 1), Damage::Full);
    let oracle = fresh.read_image(report.current);

    pixels_match(&incremental_result, &oracle, "incremental-vs-oracle")
        .expect("incremental result must be byte-identical to a fresh full render");
}

/// A frame whose damage is empty must leave the image byte-identical to the
/// previous frame, and still be presentable (the loop just blits forward).
#[test]
fn empty_damage_frame_changes_nothing() {
    let Some(mut e) = engine() else {
        return;
    };
    e.set_check_blits(true);
    let mut fl = FrameLoop::<2>::new();
    let scene = Anim::scene(4);
    let r0 = e.run_frame(&mut fl, &scene, Damage::Full);
    let before = e.read_image(r0.current);
    // Two empty frames: contents must round-trip through both images.
    let r1 = e.run_frame(&mut fl, &scene, Damage::EMPTY);
    let r2 = e.run_frame(&mut fl, &scene, Damage::EMPTY);
    assert_ne!(r1.current, r2.current, "A/B must alternate");
    let after = e.read_image(r2.current);
    pixels_match(&before, &after, "empty-damage").expect("empty damage must change no pixel");
}

/// A mid-run forced `Full` frame (the OQ-5 recovery path) must also match
/// the oracle afterwards: full render, one full blit, then incremental.
#[test]
fn forced_full_frame_recovers_incrementally() {
    let Some(mut e) = engine() else {
        return;
    };
    e.set_check_blits(true);
    let mut fl = FrameLoop::<2>::new();
    let mut anim = Anim { frame: 0 };
    let mut last = None;
    for i in 0..20 {
        let (scene, damage) = anim.next();
        let damage = if i == 10 { Damage::Full } else { damage };
        last = Some(e.run_frame(&mut fl, &scene, damage));
    }
    let result = e.read_image(last.expect("frames ran").current);

    let Some(mut fresh) = engine() else {
        unreachable!();
    };
    let mut fresh_fl = FrameLoop::<2>::new();
    let report = fresh.run_frame(&mut fresh_fl, &Anim::scene(19), Damage::Full);
    let oracle = fresh.read_image(report.current);
    pixels_match(&result, &oracle, "forced-full").expect("forced-full run must match oracle");
}

/// Golden-image test of a static scene. Committed goldens are generated
/// locally: run with `SHAPELAND_BLESS=1` to (re)write, then eyeball the PNG.
#[test]
fn static_scene_matches_golden() {
    let Some(mut e) = engine() else {
        return;
    };
    let mut fl = FrameLoop::<2>::new();
    let report = e.run_frame(&mut fl, &Anim::scene(7), Damage::Full);
    let got = e.read_image(report.current).to_rgba();

    let golden_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/static_scene.png");
    if std::env::var_os("SHAPELAND_BLESS").is_some() {
        std::fs::create_dir_all(golden_path.parent().expect("has parent")).expect("mkdir goldens");
        shapeland_render::write_png(&golden_path, &got).expect("write golden");
        eprintln!("BLESSED: wrote {}", golden_path.display());
        return;
    }
    let golden = shapeland_render::read_png(&golden_path).unwrap_or_else(|e| {
        panic!(
            "no golden at {} ({e}); generate locally with SHAPELAND_BLESS=1",
            golden_path.display()
        )
    });
    pixels_match(&got, &golden, "static-scene-golden").expect("static scene must match golden");
}
