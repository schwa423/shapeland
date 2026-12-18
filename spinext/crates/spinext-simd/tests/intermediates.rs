// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Intermediates` on `simd` (design/015, "The calls", step rl0-t).
//!
//! - `bytes` is exact and equals the canonical size computed from each
//!   raster's value (16 per entry, 4 per row start with rows + 1 starts
//!   over the span of rows holding entries, 32 for the header) for every
//!   fill of the multi-app Glyph scene and of the corpus (skipped with a
//!   note when the corpus is absent and `SPINEXT_REQUIRE_CORPUS` is
//!   unset).
//! - The timeline's queries: `completed()` is `TimelineValue::default()`
//!   before and after every call; `ready_at` of a held raster is
//!   `Some(default)`, of an unknown one `UnknownRaster`;
//!   `wait_until(default)` returns and `wait_until(new(1))` panics;
//!   `bytes` of an unknown id is `UnknownRaster`; an empty raster's
//!   `bytes` is 32 + 4, exact.
//!
//! Mutation checked (applied to `spinext-simd/src/raster.rs`, then
//! restored): `Raster::counts`, which `bytes` uses, skipping the first
//! band's first tile fails `glyph_bytes_exact` and `corpus_bytes_exact`.

use spinext_core::{
    Color, Error, FillRule, Frame, Instance, Intermediates, PreparedFill, RasterBytes, RasterId,
    Rect, Renderer, Segment, SurfaceSize, Target, TileSize, TimelineValue,
};
use spinext_simd::SimdRenderer;
use spinext_testkit::intermediates::{BytesTally, corpus_fills, glyph_fills, tally_fills};

fn make() -> SimdRenderer {
    SimdRenderer::new()
}

#[track_caller]
fn assert_all_equal(what: &str, tally: &BytesTally) {
    println!("{what}: {tally}");
    assert!(tally.rasters > 0, "{what}: no raster checked");
    assert_eq!(tally.not_exact, 0, "{what}: {tally}");
    assert_eq!(tally.differ, 0, "{what}: {tally}");
    assert_eq!(tally.rows_within_bound, tally.rasters, "{what}: {tally}");
}

#[test]
fn glyph_bytes_exact() {
    let mut r = make();
    let tally = tally_fills("Glyph", &mut r, &glyph_fills());
    assert_all_equal("simd, Glyph", &tally);
}

#[test]
fn corpus_bytes_exact() {
    let Some(files) = corpus_fills() else {
        return;
    };
    let mut r = make();
    let mut tally = BytesTally::default();
    for (name, fills) in &files {
        tally.merge(&tally_fills(name, &mut r, fills));
    }
    assert_all_equal(&format!("simd, corpus ({} files)", files.len()), &tally);
}

/// A triangle off the pixel grid.
fn triangle() -> PreparedFill {
    PreparedFill {
        segments: vec![
            Segment::new(70, 20, 610, 300),
            Segment::new(610, 300, 40, 520),
            Segment::new(40, 520, 70, 20),
        ],
        rule: FillRule::NonZero,
    }
}

#[track_caller]
fn assert_unknown<T: std::fmt::Debug>(what: &str, got: Result<T, Error>, id: RasterId) {
    match got {
        Err(Error::UnknownRaster { raster, instance }) => {
            assert_eq!(
                (raster, instance),
                (id, None),
                "{what}: the error names the id"
            );
        }
        other => panic!("{what}: {other:?}, not UnknownRaster"),
    }
}

#[track_caller]
fn assert_completed_default(what: &str, r: &SimdRenderer) {
    assert_eq!(
        Intermediates::completed(r),
        TimelineValue::default(),
        "{what}: completed"
    );
}

#[test]
fn the_timeline_queries() {
    let mut r = make();
    assert_completed_default("fresh", &r);
    assert_unknown("fresh ready_at", r.ready_at(RasterId(0)), RasterId(0));
    assert_unknown("fresh bytes", r.bytes(RasterId(0)), RasterId(0));
    r.wait_until(TimelineValue::default());
    assert_completed_default("after wait_until(default)", &r);

    let id = r.rasterize(&triangle()).expect("rasterize");
    assert_completed_default("after rasterize", &r);
    assert_eq!(r.ready_at(id), Ok(Some(TimelineValue::default())));
    let empty = r
        .rasterize(&PreparedFill {
            segments: Vec::new(),
            rule: FillRule::NonZero,
        })
        .expect("an empty fill rasterizes");
    assert_eq!(r.ready_at(empty), Ok(Some(TimelineValue::default())));
    assert!(
        r.raster_value(empty).expect("value").is_empty(),
        "the empty fill's raster is empty"
    );
    assert_eq!(
        r.bytes(empty),
        Ok(RasterBytes {
            bytes: 32 + 4,
            exact: true
        }),
        "an empty raster: its header and one row start"
    );
    assert_completed_default("after raster_value", &r);

    let size = SurfaceSize::new(24, 20);
    let mut frame = Frame::new(size, Color::new(10, 10, 10, 255));
    frame.instances = vec![Instance {
        raster: id,
        dx: 0,
        dy: 0,
        color: Color::new(0, 120, 200, 255),
        opacity: 230,
        clip: Rect::new(-1 << 20, -1 << 20, 1 << 20, 1 << 20),
        group: 0,
    }];
    frame.damage = vec![Rect::of_surface(size)];
    let mut target = Target::new(size);
    r.render(&frame, TileSize::T16, &mut target)
        .expect("render");
    assert_completed_default("after render", &r);
    assert_eq!(r.ready_at(id), Ok(Some(TimelineValue::default())));
    r.wait_until(TimelineValue::default());

    r.release(id).expect("release");
    assert_completed_default("after release", &r);
    assert_unknown("released ready_at", r.ready_at(id), id);
    assert_unknown("released bytes", r.bytes(id), id);
    assert_eq!(r.ready_at(empty), Ok(Some(TimelineValue::default())));
    assert_unknown("never given", r.ready_at(RasterId(1000)), RasterId(1000));
}

#[test]
#[should_panic(expected = "is above the last value issued")]
fn wait_until_above_default_panics() {
    let r = make();
    r.wait_until(TimelineValue::new(1));
}

#[test]
#[should_panic(expected = "is above the last value issued")]
fn wait_until_above_default_panics_with_rasters_held() {
    let mut r = make();
    r.rasterize(&triangle()).expect("rasterize");
    r.wait_until(TimelineValue::new(1));
}
