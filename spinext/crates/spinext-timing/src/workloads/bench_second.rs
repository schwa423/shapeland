// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `bench-second` blocks (design/017, step g7, "The `bench-second`
//! blocks"): the `bench` blocks' views without markers, and a level
//! crossing, drawn by the demo's frame builder under the second
//! preparation, `metal` rendering in place, back to back, offscreen.
//!
//! A unit ([`super::BENCH_SECOND_UNITS`]) loads its scene as the `bench`
//! unit of the same name does ([`load_unit`]) and runs one block for each
//! kind of [`second_kinds_of`]: the scene's `bench` kinds (with
//! [`scripted_views`]' views), the crossing ([`crossing_views`]: home and
//! home times [`super::bench::CROSS_ZOOM`], so that every frame changes
//! the retention layer's level), then the four crossing kinds of
//! design/018 (section 5) on the crossing's views, one frame kind each.
//! `--bench-only` does not apply.
//!
//! Before timing, a new `metal` stage under [`Preparation::Second`] draws
//! views A, B and A again, each frame equal byte for byte to the one a new
//! reference stage under [`Preparation::Second`] draws in the same order
//! (`cpu` for Tiger, `simd` for Paris, as the `bench` blocks), so that
//! both replay one level sequence; both stages, and so the timed frames
//! drawn on the `metal` one, are at the block's levels kept
//! ([`levels_kept`]: 2 for the back kinds, 1 for every other). Then a
//! `flush()`, and the renderer's
//! `bound_overflows` is read (0, else the block is an error); for a
//! crossing kind, the check's stage first rehearses the kind's timed
//! frame ([`crossing_rehearsal`]) before that `flush()`. The timed frames
//! and their rows are the `bench` blocks' without markers
//! ([`bench_time`]); a crossing kind's timed frame is always its timed
//! view ([`crossing_timed`]), each after the kind's set-up frames
//! ([`SetupFrames`], untimed).
//!
//! Items: the `bench` blocks' (over the two steady frames, B after A and
//! A after B, design/019's `early`, `early_deferred` and `chains`
//! included), then for each frame of the check, `_A`, `_B` and `_A2`,
//! its [`SecondBuilt`]'s counts, then `bound_overflows`; for a crossing
//! kind, then the rehearsed timed frame's counts as `_T` items.

use objc2::Message;
use spinext_core::{SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::{FlushLog, Hooks, KeyLog};

use super::bench::{
    SecondKind, bench_second_block, crossing_views, scripted_views, second_kinds_of,
};
use super::bench_blocks::{
    BenchUnit, Checked, bench_time, draw, flush_items, load_unit, timed_frame,
};
use super::crossing::{crossing_rehearsal, crossing_setup, crossing_timed};
use super::host::{FrameOut, Frames, Host, Pace};
use crate::demo::frame::{Built, DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage};
use crate::demo::view::{RendererKind, View};

/// The `bench-second` unit `unit` (`{scene}-{W}x{H}`): its blocks, as the
/// module says.
pub(super) fn bench_second_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let u = load_unit(unit)?;
    let tile = h.tile();
    let samples = h.params.b2b_samples;
    for kind in second_kinds_of(u.name) {
        let views = match kind {
            SecondKind::Bench(k) => scripted_views(k, u.home, u.dims),
            SecondKind::Crossing
            | SecondKind::CrossingIn
            | SecondKind::CrossingOut
            | SecondKind::CrossingBackIn
            | SecondKind::CrossingBackOut => crossing_views(u.home, u.dims),
        }
        .ok_or_else(|| format!("bench-second {unit} {}: no second view", kind.name()))?;
        let block = bench_second_block(u.name, u.dims, kind);
        let checked = second_check(&block, &u, kind, &views, tile)?;
        if crossing_timed(kind, &views).is_none() {
            bench_time(
                h,
                &block,
                checked,
                (&u.demo, u.size, tile, samples),
                &views,
                false,
            )?;
            continue;
        }
        let (stage, device, items) = checked;
        let mut frames = SetupFrames {
            stage,
            scene: &u.demo,
            kind,
            views,
            size: u.size,
            tile,
        };
        h.block(block, Pace::B2b, samples, &device, &mut frames, items)?;
    }
    Ok(())
}

/// A crossing block's frames (design/018, section 5): `setup` is
/// [`super::crossing::crossing_setup`], `frame` is [`bench_time`]'s frame
/// body with the view [`super::crossing::crossing_timed`] gives.
pub(super) struct SetupFrames<'a> {
    pub(super) stage: Stage,
    pub(super) scene: &'a DemoScene,
    pub(super) kind: SecondKind,
    pub(super) views: [View; 2],
    pub(super) size: SurfaceSize,
    pub(super) tile: TileSize,
}

impl Frames for SetupFrames<'_> {
    fn setup(&mut self) -> Result<(), String> {
        crossing_setup(
            &mut self.stage,
            self.scene,
            self.kind,
            &self.views,
            self.size,
            self.tile,
        )
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let view = crossing_timed(self.kind, &self.views)
            .ok_or_else(|| format!("{}: no timed view", self.kind.name()))?;
        timed_frame(
            &mut self.stage,
            self.scene,
            &view,
            self.size,
            self.tile,
            false,
        )
    }
}

/// A block's levels kept (design/018 section 5): 2 for the back kinds,
/// whose timed frame returns to the level kept; 1 for every other kind.
/// Both stages of the check and the timed stage use it.
pub(super) fn levels_kept(kind: SecondKind) -> u8 {
    match kind {
        SecondKind::CrossingBackIn | SecondKind::CrossingBackOut => 2,
        SecondKind::Bench(_)
        | SecondKind::Crossing
        | SecondKind::CrossingIn
        | SecondKind::CrossingOut => 1,
    }
}

/// The frame names of the check's three frames, as item suffixes.
pub(super) const FRAMES: [&str; 3] = ["A", "B", "A2"];

/// A `bench-second` block's stage after its pixel check on views A, B,
/// A, the device, and its items, as the module says.
pub(super) fn second_check(
    block: &str,
    u: &BenchUnit,
    kind: SecondKind,
    views: &[View; 2],
    tile: TileSize,
) -> Result<Checked, String> {
    let fail = |e: String| format!("{block}: {e}");
    let mut reference = Stage::with_preparation(u.reference, Preparation::Second).map_err(fail)?;
    let mut stage =
        Stage::with_preparation(RendererKind::Metal, Preparation::Second).map_err(fail)?;
    let n = levels_kept(kind);
    reference.set_levels_kept(n);
    stage.set_levels_kept(n);
    let DemoRenderer::Metal(r) = stage.renderer() else {
        return Err(fail("a bench stage is metal's".into()));
    };
    r.set_probe(false).map_err(fail)?;
    let device = r.device().retain();
    let mut frames: Vec<(Built, KeyLog, SecondBuilt)> = Vec::new();
    let mut logs: Vec<FlushLog> = Vec::new();
    for i in 0..3 {
        let view = &views[i % 2];
        let mut target = Target::new(u.size);
        reference
            .draw_into(&u.demo, view, u.demo.background, tile, &mut target)
            .map_err(|e| fail(format!("reference: {e}")))?;
        let want = target.into_bytes();
        let (built, pixels, keys) =
            draw(&mut stage, &u.demo, view, u.size, tile, true).map_err(fail)?;
        let got = pixels.expect("read");
        if got != want {
            let n = got
                .chunks(4)
                .zip(want.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            return Err(fail(format!(
                "view {} differs from the reference at {n} pixels",
                ["A", "B"][i % 2]
            )));
        }
        let second = stage
            .second()
            .ok_or_else(|| fail("no second preparation counts".into()))?;
        let DemoRenderer::Metal(r) = stage.renderer() else {
            return Err(fail("a bench stage is metal's".into()));
        };
        // `draw`'s release flushes nothing: the log is the render's.
        logs.push(r.flush_log());
        frames.push((built, keys, second));
    }
    let rehearsal = match crossing_timed(kind, views) {
        Some(_) => Some(
            crossing_rehearsal(&mut stage, &u.demo, kind, views, u.size, tile)
                .map_err(|e| fail(format!("rehearsal: {e}")))?,
        ),
        None => None,
    };
    let DemoRenderer::Metal(r) = stage.renderer() else {
        return Err(fail("a bench stage is metal's".into()));
    };
    r.flush();
    let overflows = r.bound_overflows();
    if overflows != 0 {
        return Err(fail(format!(
            "bound_overflows is {overflows} after the check"
        )));
    }
    r.take_render_times();
    r.take_flush_times();
    let mut items: Vec<(String, String)> = vec![
        (
            "pixels".into(),
            format!("{}; both under the second preparation", u.reference_note),
        ),
        (
            "note".into(),
            if rehearsal.is_some() {
                format!(
                    "{} frames are its timed view, each after its set-up frames; items are B \
                     after A, A after B, the _A, _B, _A2 items the check's frames A, B, A, and \
                     the _T items a timed frame rehearsed after the check; scene file {}; \
                     prepare_wall is the build and the release",
                    kind.name(),
                    u.source
                )
            } else {
                format!(
                    "{} frames alternate views A and B; items are B after A, A after B, and \
                     the _A, _B, _A2 items the check's frames A, B, A; scene file {}; \
                     prepare_wall is the build and the release",
                    kind.name(),
                    u.source
                )
            },
        ),
    ];
    let steady: Vec<(&Built, &KeyLog)> = frames[1..].iter().map(|(b, k, _)| (b, k)).collect();
    items.extend(steady_items(&steady, &logs[1..]));
    for (v, (_, _, s)) in FRAMES.iter().zip(&frames) {
        items.extend(second_items(v, s));
    }
    items.push(("bound_overflows".into(), overflows.to_string()));
    if let Some(t) = &rehearsal {
        items.extend(second_items("T", t));
    }
    Ok((stage, device, items))
}

/// The items over a check's steady frames (B after A, A after B), in the
/// document's order, each frame's value joined by a comma: what each
/// build did and each render's candidates, then [`flush_items`] of their
/// `logs`.
pub(super) fn steady_items(
    steady: &[(&Built, &KeyLog)],
    logs: &[FlushLog],
) -> Vec<(String, String)> {
    let pair = |f: &dyn Fn(&Built, &KeyLog) -> String| -> String {
        steady
            .iter()
            .map(|(b, k)| f(b, k))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut items: Vec<(String, String)> = vec![
        (
            "fills_in_view".into(),
            pair(&|b, _| b.frame.instances.len().to_string()),
        ),
        (
            "fills_prepared".into(),
            pair(&|b, _| b.prepared.to_string()),
        ),
        ("fills_clipped".into(), pair(&|b, _| b.clipped.to_string())),
        ("fills_culled".into(), pair(&|b, _| b.culled.to_string())),
        (
            "segments_prepared".into(),
            pair(&|b, _| b.segments.to_string()),
        ),
        ("candidates".into(), pair(&|_, k| k.candidates.to_string())),
    ];
    items.extend(flush_items(logs));
    if steady.iter().any(|(b, _)| b.shortened > 0) {
        items.push((
            "segments_shortened".into(),
            pair(&|b, _| b.shortened.to_string()),
        ));
    }
    items
}

/// A check frame's [`SecondBuilt`] as items, their names ending `_{v}`.
pub(super) fn second_items(v: &str, s: &SecondBuilt) -> Vec<(String, String)> {
    [
        ("level", s.level.to_string()),
        ("fills_placed", s.placed.to_string()),
        ("segments_placed", s.placed_segments.to_string()),
        ("fills_refused", s.refused.to_string()),
        ("paths_uploaded", s.uploaded.to_string()),
        ("flats_released", s.flats_released.to_string()),
        ("flats_held", s.flats_held.to_string()),
        ("flat_bytes_held", s.flat_bytes_held.to_string()),
    ]
    .into_iter()
    .map(|(k, x)| (format!("{k}_{v}"), x))
    .collect()
}

#[cfg(test)]
mod tests {
    //! Mutations, run and restored (D-19): `SetupFrames::frame` building
    //! view A whatever the kind (`self.views[0]` for `crossing_timed`'s
    //! view): caught by `setup_frames_frame_builds_the_timed_view` (the
    //! `-in` kinds' frames at A's level). `SetupFrames::setup` doing
    //! nothing: caught by the same test (`crossing-in`'s first frame
    //! releases no flat).
    //! `setup_runs_before_every_frame` needs a Metal device, so no
    //! mutation was run against it. `levels_kept` giving 1 for
    //! `CrossingBackOut`: caught by
    //! `levels_kept_two_for_the_back_kinds_only`.

    use super::*;
    use crate::demo::frame::load_scene;
    use crate::demo::scenes::Home;
    use crate::workloads::Params;

    /// A scene written for the tests: fills spread over the view box, so
    /// that the crossing's B keeps some and culls others.
    const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 110">
  <rect x="9" y="11" width="47" height="31" fill="#b02818"/>
  <path d="M 64 14 C 108 0 118 52 72 58 Z" fill="#1848b8" stroke="#0c0c0c" stroke-width="3"/>
  <ellipse cx="40" cy="74" rx="24" ry="15" fill="#18a038"/>
  <path d="M 124 12 h 26 v 60 h -26 Z M 130 24 h 14 v 36 h -14 Z" fill="#d89800" fill-rule="evenodd"/>
</svg>"##;

    const DIMS: (u32, u32) = (300, 200);
    const SIZE: SurfaceSize = SurfaceSize::new(300, 200);

    const CROSSINGS: [SecondKind; 4] = [
        SecondKind::CrossingIn,
        SecondKind::CrossingOut,
        SecondKind::CrossingBackIn,
        SecondKind::CrossingBackOut,
    ];

    fn scene() -> DemoScene {
        load_scene("test", SCENE, Home::SceneSize, 1).unwrap()
    }

    fn views(scene: &DemoScene) -> [View; 2] {
        crossing_views(View::home(scene.home, DIMS).unwrap(), DIMS).unwrap()
    }

    fn second_stage(kind: RendererKind) -> Stage {
        Stage::with_preparation(kind, Preparation::Second).unwrap()
    }

    /// The timed frame's counts of `kind`'s rehearsal on a fresh `cpu`
    /// stage.
    fn rehearsed(scene: &DemoScene, kind: SecondKind, views: &[View; 2]) -> SecondBuilt {
        let mut stage = second_stage(RendererKind::Cpu);
        crossing_rehearsal(&mut stage, scene, kind, views, SIZE, TileSize::T16).unwrap()
    }

    /// `SetupFrames` on a `cpu` stage, twice `setup` then `frame`: the
    /// frame builds before it finds no `metal` renderer and refuses, so
    /// the stage's counts are its build's. Each equals the rehearsal's
    /// timed frame: the view `crossing_timed` gives, after the set-up.
    #[test]
    fn setup_frames_frame_builds_the_timed_view() {
        let scene = scene();
        let views = views(&scene);
        let [a, b] = views;
        let level = |v: &View| {
            let mut s = second_stage(RendererKind::Cpu);
            let mut target = Target::new(SIZE);
            s.draw_into(&scene, v, scene.background, TileSize::T16, &mut target)
                .unwrap();
            s.level().unwrap()
        };
        assert_ne!(level(&a), level(&b), "A and B at one level");
        for kind in CROSSINGS {
            let what = kind.name();
            let want = rehearsed(&scene, kind, &views);
            assert!(want.uploaded > 0, "{what}: the timed frame uploads");
            let mut frames = SetupFrames {
                stage: second_stage(RendererKind::Cpu),
                scene: &scene,
                kind,
                views,
                size: SIZE,
                tile: TileSize::T16,
            };
            for i in 0..2 {
                frames.setup().unwrap();
                let e = frames.frame().err().expect("a cpu stage refused");
                assert_eq!(e, "a bench stage is metal's", "{what}");
                assert_eq!(frames.stage.second(), Some(want), "{what}: frame {i}");
            }
        }
    }

    /// [`SetupFrames`] wrapped to record the harness's calls: `s` for a
    /// `setup`, `f` for a `frame`, each frame's counts.
    struct Recorder<'a> {
        inner: SetupFrames<'a>,
        calls: String,
        counts: Vec<Option<SecondBuilt>>,
    }

    impl Frames for Recorder<'_> {
        fn setup(&mut self) -> Result<(), String> {
            self.calls.push('s');
            self.inner.setup()
        }

        fn frame(&mut self) -> Result<FrameOut, String> {
            self.calls.push('f');
            let out = self.inner.frame();
            self.counts.push(self.inner.stage.second());
            out
        }
    }

    /// On the GPU (only with `SPINEXT_REQUIRE_METAL=1`, otherwise a skip
    /// line and a pass): a crossing block's frames run by the host's b2b
    /// block, as `bench_second_part` runs them: every warm-up and timed
    /// frame directly after a `setup`, and each frame's counts the
    /// rehearsal's timed frame on `cpu`.
    #[test]
    fn setup_runs_before_every_frame() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: setup_runs_before_every_frame: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        let scene = scene();
        let views = views(&scene);
        let params = Params {
            b2b_samples: 3,
            ..Params::default()
        };
        let mut h = Host::for_tests(params).unwrap();
        for kind in [SecondKind::CrossingIn, SecondKind::CrossingBackOut] {
            let what = kind.name();
            let want = rehearsed(&scene, kind, &views);
            let mut stage = second_stage(RendererKind::Metal);
            let DemoRenderer::Metal(r) = stage.renderer() else {
                panic!("a metal stage");
            };
            let device = r.device().retain();
            let mut rec = Recorder {
                inner: SetupFrames {
                    stage,
                    scene: &scene,
                    kind,
                    views,
                    size: SIZE,
                    tile: TileSize::T16,
                },
                calls: String::new(),
                counts: Vec::new(),
            };
            h.block(
                what.to_string(),
                Pace::B2b,
                3,
                &device,
                &mut rec,
                Vec::new(),
            )
            .unwrap();
            let block = h.blocks.last().unwrap();
            assert_eq!(block.frames.len(), 3, "{what}: timed frames");
            let warmup: usize = block
                .items
                .iter()
                .find(|(k, _)| k == "warmup_frames")
                .map(|(_, v)| v.parse().unwrap())
                .unwrap();
            let n = warmup + 3;
            assert_eq!(rec.calls, "sf".repeat(n), "{what}: calls");
            assert_eq!(
                rec.counts,
                vec![Some(want); n],
                "{what}: every frame's counts"
            );
        }
    }

    /// The per-frame items: every count of a frame's `SecondBuilt`, named
    /// with its frame's suffix, in the document's order.
    #[test]
    fn second_items_name_each_count_by_frame() {
        let s = SecondBuilt {
            level: 8.0,
            placed: 1,
            placed_segments: 2,
            refused: 3,
            uploaded: 4,
            flats_released: 5,
            flats_held: 6,
            flat_bytes_held: 7,
        };
        let items = second_items("A2", &s);
        let names: Vec<&str> = items.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "level_A2",
                "fills_placed_A2",
                "segments_placed_A2",
                "fills_refused_A2",
                "paths_uploaded_A2",
                "flats_released_A2",
                "flats_held_A2",
                "flat_bytes_held_A2",
            ]
        );
        let values: Vec<&str> = items.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["8", "1", "2", "3", "4", "5", "6", "7"]);
    }

    /// design/018 section 5: levels kept 2 for the two back kinds only;
    /// the `bench` kinds, `crossing` and the cold kinds stay at 1.
    #[test]
    fn levels_kept_two_for_the_back_kinds_only() {
        use crate::workloads::bench::BenchKind;
        let mut kinds: Vec<SecondKind> =
            BenchKind::ALL.into_iter().map(SecondKind::Bench).collect();
        kinds.extend([
            SecondKind::Crossing,
            SecondKind::CrossingIn,
            SecondKind::CrossingOut,
        ]);
        for k in kinds {
            assert_eq!(levels_kept(k), 1, "{}", k.name());
        }
        for k in [SecondKind::CrossingBackIn, SecondKind::CrossingBackOut] {
            assert_eq!(levels_kept(k), 2, "{}", k.name());
        }
    }
}
