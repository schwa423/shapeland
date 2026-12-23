// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu` against the frozen goldens, and their regeneration.
//!
//! The goldens are `cpu`'s own whole-frame output, so `goldens_match`
//! fails only when `cpu`, the shared preparation or a golden scene has
//! changed since they were written. To rewrite them on purpose:
//!
//! ```text
//! SPINEXT_REGENERATE_GOLDENS=1 cargo test -p spinext-cpu --test goldens -- --ignored
//! ```

use spinext_core::{Error, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_testkit::conformance::{Check, KEPT_FAILURES, Report, assert_conforms};
use spinext_testkit::goldens::{self, Content, REGENERATE_VAR, RenderError, Source};
use spinext_testkit::multiapp::Granularity;

/// Requires the goldens check to have run cases with no failures.
#[track_caller]
fn assert_clean(report: &Report) {
    let summary = report
        .summary(Check::Goldens)
        .unwrap_or_else(|| panic!("the goldens check did not report\n{report}"));
    assert!(
        summary.cases > 0,
        "the goldens check ran no cases\n{report}"
    );
    assert_conforms(report);
}

/// Every golden scene, at tile sizes 4, 8 and 16, matches its golden.
#[test]
fn goldens_match() {
    let mut r = CpuRenderer::new();
    let report = goldens::check_goldens(spinext_core::prepare, &mut r);
    assert_clean(&report);
    let list = goldens::load_list().expect("goldens.txt");
    let builtin = list
        .iter()
        .filter(|g| Source::of(&g.name) != Some(Source::Corpus))
        .count();
    let cases = report.summary(Check::Goldens).map_or(0, |s| s.cases);
    if goldens::corpus_entries().is_ok() && spinext_testkit::corpus::corpus_tests_dir().is_dir() {
        assert_eq!(cases, list.len(), "every golden compared\n{report}");
    } else {
        assert_eq!(cases, builtin, "every non-corpus golden compared\n{report}");
    }
}

/// Wraps `cpu` and changes one byte of the target after every render of
/// a frame whose surface has `width` columns, at the tile sizes in
/// `tiles`.
struct OneByteOff {
    inner: CpuRenderer,
    width: u32,
    tiles: &'static [TileSize],
}

impl Renderer for OneByteOff {
    fn name(&self) -> &str {
        "one byte off"
    }
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.inner.rasterize(fill)
    }
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.inner.release(raster)
    }
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.inner.raster_value(raster)
    }
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.inner.render(frame, tile, target)?;
        if frame.size.width == self.width && self.tiles.contains(&tile) {
            let bytes = target.as_bytes_mut();
            let last = bytes.len() - 1;
            bytes[last / 2] ^= 1;
        }
        Ok(())
    }
}

/// The goldens of the multi-app scenes only.
fn multiapp_only(name: &str) -> bool {
    Source::of(name) == Some(Source::MultiApp)
}

/// The surface width of the multi-app goldens. [`OneByteOff`] changes
/// the frames of this width only, so the tests below rely on no other
/// non-corpus scene having it; the second half of
/// `one_changed_byte_fails_the_golden()` checks that.
fn multiapp_width() -> u32 {
    goldens::pinned_multiapp_config(Granularity::Glyph)
        .size
        .width
}

/// One changed byte at every tile size fails the comparison with the
/// golden, for every scene it touches and no other.
#[test]
fn one_changed_byte_fails_the_golden() {
    let mut r = OneByteOff {
        inner: CpuRenderer::new(),
        width: multiapp_width(),
        tiles: &TileSize::ALL,
    };
    let report = goldens::check_goldens_where(spinext_core::prepare, &mut r, &multiapp_only);
    let summary = report.summary(Check::Goldens).expect("a summary");
    assert_eq!(summary.cases, 3, "{report}");
    assert_eq!(summary.failures, 3, "{report}");
    let failures: Vec<_> = report.failures_of(Check::Goldens).collect();
    assert!(failures.iter().all(|f| f.rule == "R46"), "{report}");
    for name in ["multiapp/glyph", "multiapp/line", "multiapp/paragraph"] {
        assert!(
            failures.iter().any(|f| f.case == format!("{name} at T4")),
            "{name} not failed\n{report}"
        );
    }

    // The same renderer passes where it changes nothing.
    let report = goldens::check_goldens_where(spinext_core::prepare, &mut r, &|n| {
        !matches!(Source::of(n), Some(Source::Corpus | Source::MultiApp))
    });
    assert!(report.is_ok(), "{report}");
}

/// One changed byte at one tile size fails both the tile-size agreement
/// (R45) and the golden at that tile size.
#[test]
fn one_changed_byte_at_one_tile_size_fails() {
    let mut r = OneByteOff {
        inner: CpuRenderer::new(),
        width: multiapp_width(),
        tiles: &[TileSize::T16],
    };
    let report =
        goldens::check_goldens_where(spinext_core::prepare, &mut r, &|n| n == "multiapp/line");
    let summary = report.summary(Check::Goldens).expect("a summary");
    assert_eq!(summary.cases, 1, "{report}");
    let rules: Vec<(&str, &str)> = report
        .failures_of(Check::Goldens)
        .map(|f| (f.rule, f.case.as_str()))
        .collect();
    assert_eq!(
        rules,
        [("R45", "multiapp/line"), ("R46", "multiapp/line at T16")],
        "{report}"
    );
}

/// Wraps `cpu` and fails every render.
struct RenderFails(CpuRenderer);

impl Renderer for RenderFails {
    fn name(&self) -> &str {
        "render fails"
    }
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.0.rasterize(fill)
    }
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.0.release(raster)
    }
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.0.raster_value(raster)
    }
    fn render(&mut self, _: &Frame, _: TileSize, _: &mut Target) -> Result<(), Error> {
        Err(Error::TooManyInstances { count: 0 })
    }
}

/// A renderer whose every render fails gets one R7 failure per selected
/// scene, and no other failure.
#[test]
fn a_failing_render_fails_each_scene() {
    let mut r = RenderFails(CpuRenderer::new());
    let report = goldens::check_goldens_where(spinext_core::prepare, &mut r, &|n| {
        Source::of(n) != Some(Source::Corpus)
    });
    let builtin: Vec<String> = goldens::builtin_scenes()
        .into_iter()
        .map(|s| s.name)
        .collect();
    let summary = report.summary(Check::Goldens).expect("a summary");
    assert_eq!(summary.cases, builtin.len(), "{report}");
    assert_eq!(summary.failures, builtin.len(), "{report}");
    let failures: Vec<(&str, &str)> = report
        .failures_of(Check::Goldens)
        .map(|f| (f.rule, f.case.as_str()))
        .collect();
    // The report keeps the first `KEPT_FAILURES` of a rule and counts the
    // rest, as `summary.failures` did above.
    let expected: Vec<(&str, &str)> = builtin
        .iter()
        .take(KEPT_FAILURES)
        .map(|n| ("R7", n.as_str()))
        .collect();
    assert_eq!(failures, expected, "{report}");
}

/// Wraps `cpu` and refuses the rasterize call of number `refuse`
/// (0-based), counting calls in `calls`.
struct RasterizeFails {
    inner: CpuRenderer,
    refuse: usize,
    calls: usize,
}

impl Renderer for RasterizeFails {
    fn name(&self) -> &str {
        "rasterize fails"
    }
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let call = self.calls;
        self.calls += 1;
        if call == self.refuse {
            return Err(Error::TooManyInstances { count: 0 });
        }
        self.inner.rasterize(fill)
    }
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.inner.release(raster)
    }
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.inner.raster_value(raster)
    }
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.inner.render(frame, tile, target)
    }
}

/// A refused rasterize names the fill: a scene description's by its
/// `FillId`, which need not be its position, and a prepared fill by its
/// index.
#[test]
fn a_refused_rasterize_names_the_fill() {
    let refusing = |refuse: usize| RasterizeFails {
        inner: CpuRenderer::new(),
        refuse,
        calls: 0,
    };
    let scenes = goldens::builtin_scenes();

    // The first scene description with a fill whose id is not its
    // position among the scene's fills, and that position.
    let (scene, k, id) = scenes
        .iter()
        .find_map(|s| match &s.content {
            Content::Scene(desc) => desc
                .fills
                .keys()
                .enumerate()
                .find(|&(k, id)| id.0 as usize != k)
                .map(|(k, &id)| (s, k, id)),
            Content::Prepared { .. } => None,
        })
        .expect("a scene description with a fill id that is not its position");
    let mut r = refusing(k);
    match goldens::render_scene(spinext_core::prepare, &mut r, scene) {
        Err(RenderError::RasterizeScene(got, _)) => assert_eq!(got, id, "{}", scene.name),
        other => panic!(
            "{}: expected RasterizeScene({id:?}), got {other:?}",
            scene.name
        ),
    }

    // A prepared scene with at least two fills, refusing the second.
    let scene = scenes
        .iter()
        .find(|s| matches!(&s.content, Content::Prepared { fills, .. } if fills.len() >= 2))
        .expect("a prepared scene with two fills");
    let mut r = refusing(1);
    match goldens::render_scene(spinext_core::prepare, &mut r, scene) {
        Err(RenderError::RasterizePrepared(got, _)) => assert_eq!(got, 1, "{}", scene.name),
        other => panic!(
            "{}: expected RasterizePrepared(1), got {other:?}",
            scene.name
        ),
    }
}

/// Rewrites the golden files from `cpu`. Ignored; refuses to run unless
/// `SPINEXT_REGENERATE_GOLDENS` is set. Needs the corpus.
#[test]
#[ignore = "rewrites the goldens; set SPINEXT_REGENERATE_GOLDENS=1 and run with --ignored"]
fn regenerate_goldens() {
    assert!(
        goldens::regeneration_requested(),
        "refusing to rewrite the goldens: set {REGENERATE_VAR}=1 to regenerate them"
    );
    let mut r = CpuRenderer::new();
    let done = goldens::regenerate(spinext_core::prepare, &mut r).unwrap_or_else(|e| panic!("{e}"));
    println!("goldens per source: {:?}", done.per_source);
    for file in &done.files {
        println!("wrote {}", file.display());
    }
}

/// Every golden scene with images, at tile sizes 4, 8 and 16, matches its
/// golden.
#[test]
#[ignore = "i5"]
fn image_goldens_match() {
    let report = goldens::check_goldens_images(&mut CpuRenderer::new());
    assert_conforms(&report);
    let cases = report.summary(Check::Goldens).map_or(0, |s| s.cases);
    let list = goldens::load_image_list().expect("goldens-images.txt");
    assert_eq!(cases, list.len(), "every golden compared\n{report}");
}

/// Writes `goldens-images.txt` from `cpu`. Ignored, and does nothing
/// unless `SPINEXT_WRITE_GOLDENS_IMAGES` is set to 1: the variable of the
/// other goldens does not rewrite this list, and a run of every ignored
/// test does not either.
#[test]
#[ignore = "writes goldens-images.txt; set SPINEXT_WRITE_GOLDENS_IMAGES=1 and run with --ignored"]
fn regenerate_image_goldens() {
    let var = goldens::WRITE_IMAGES_VAR;
    if std::env::var(var).as_deref() != Ok("1") {
        println!("SKIPPED: {var} is not 1");
        return;
    }
    let path =
        goldens::regenerate_images(&mut CpuRenderer::new()).unwrap_or_else(|e| panic!("{e}"));
    println!("wrote {}", path.display());
}
