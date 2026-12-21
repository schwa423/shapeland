// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `bench-second` blocks (design/017, step g7, "The `bench-second`
//! blocks"): the `bench` blocks' views without markers, and a level
//! crossing, drawn by the demo's frame builder under the second
//! preparation, `metal` rendering in place, back to back, offscreen.
//!
//! A unit ([`super::BENCH_SECOND_UNITS`]) loads its scene as the `bench`
//! unit of the same name does ([`load_unit`]) and runs one block for each
//! kind of [`kinds_of`] (with [`scripted_views`]' views) and one for the
//! crossing ([`crossing_views`]: home and home times
//! [`super::bench::CROSS_ZOOM`], so that every frame changes the
//! retention layer's level). `--bench-only` does not apply.
//!
//! Before timing, a new `metal` stage under [`Preparation::Second`] draws
//! views A, B and A again, each frame equal byte for byte to the one a new
//! reference stage under [`Preparation::Second`] draws in the same order
//! (`cpu` for Tiger, `simd` for Paris, as the `bench` blocks), so that
//! both replay one level sequence. Then a `flush()`, and the renderer's
//! `bound_overflows` is read (0, else the block is an error). The timed
//! frames and their rows are the `bench` blocks' without markers
//! ([`bench_time`]).
//!
//! Items: the `bench` blocks' (over the two steady frames, B after A and
//! A after B), then for each frame of the check, `_A`, `_B` and `_A2`,
//! its [`SecondBuilt`]'s counts, then `bound_overflows`.

use objc2::Message;
use spinext_core::{SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::{Hooks, KeyLog};

use super::bench::{SecondKind, bench_second_block, crossing_views, kinds_of, scripted_views};
use super::bench_blocks::{BenchUnit, Checked, bench_time, draw, load_unit};
use super::host::{FrameOut, Frames, Host};
use crate::demo::frame::{Built, DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage};
use crate::demo::view::{RendererKind, View};

/// The `bench-second` unit `unit` (`{scene}-{W}x{H}`): its blocks, as the
/// module says.
pub(super) fn bench_second_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let u = load_unit(unit)?;
    let tile = h.tile();
    let samples = h.params.b2b_samples;
    let kinds = kinds_of(u.name)
        .iter()
        .map(|&k| SecondKind::Bench(k))
        .chain([SecondKind::Crossing]);
    for kind in kinds {
        let views = match kind {
            SecondKind::Bench(k) => scripted_views(k, u.home, u.dims),
            SecondKind::Crossing => crossing_views(u.home, u.dims),
            SecondKind::CrossingIn
            | SecondKind::CrossingOut
            | SecondKind::CrossingBackIn
            | SecondKind::CrossingBackOut => todo!("h0: the crossing kinds' blocks"),
        }
        .ok_or_else(|| format!("bench-second {unit} {}: no second view", kind.name()))?;
        let block = bench_second_block(u.name, u.dims, kind);
        let checked = second_check(&block, &u, kind, &views, tile)?;
        bench_time(
            h,
            &block,
            checked,
            (&u.demo, u.size, tile, samples),
            &views,
            false,
        )?;
    }
    Ok(())
}

/// A crossing block's frames (design/018, section 5): `setup` is
/// [`super::crossing::crossing_setup`], `frame` is [`bench_time`]'s frame
/// body with the view [`super::crossing::crossing_timed`] gives.
#[allow(dead_code)]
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
        todo!("h0: SetupFrames::setup")
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        todo!("h0: SetupFrames::frame")
    }
}

/// The frame names of the check's three frames, as item suffixes.
const FRAMES: [&str; 3] = ["A", "B", "A2"];

/// A `bench-second` block's stage after its pixel check on views A, B,
/// A, the device, and its items, as the module says.
fn second_check(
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
    let DemoRenderer::Metal(r) = stage.renderer() else {
        return Err(fail("a bench stage is metal's".into()));
    };
    r.set_probe(false).map_err(fail)?;
    let device = r.device().retain();
    let mut frames: Vec<(Built, KeyLog, SecondBuilt)> = Vec::new();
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
        frames.push((built, keys, second));
    }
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
    let steady = &frames[1..];
    let pair = |f: &dyn Fn(&Built, &KeyLog) -> String| -> String {
        steady
            .iter()
            .map(|(b, k, _)| f(b, k))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut items: Vec<(String, String)> = vec![
        (
            "pixels".into(),
            format!("{}; both under the second preparation", u.reference_note),
        ),
        (
            "note".into(),
            format!(
                "{} frames alternate views A and B; items are B after A, A after B, and the \
                 _A, _B, _A2 items the check's frames A, B, A; scene file {}; prepare_wall is \
                 the build and the release",
                kind.name(),
                u.source
            ),
        ),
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
    if steady.iter().any(|(b, _, _)| b.shortened > 0) {
        items.push((
            "segments_shortened".into(),
            pair(&|b, _| b.shortened.to_string()),
        ));
    }
    for (v, (_, _, s)) in FRAMES.iter().zip(&frames) {
        items.extend(second_items(v, s));
    }
    items.push(("bound_overflows".into(), overflows.to_string()));
    Ok((stage, device, items))
}

/// A check frame's [`SecondBuilt`] as items, their names ending `_{v}`.
fn second_items(v: &str, s: &SecondBuilt) -> Vec<(String, String)> {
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
    use super::*;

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
}
