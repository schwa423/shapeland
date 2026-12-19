// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu` under the second preparation (design/016 step p3-3): the
//! adapters against the reference, the conformance checks that take a
//! preparation function run with the adapters, the goldens under R19b
//! (`goldens/goldens-flat.txt`) and their writer, the corpus's counts,
//! and the tests of the tests: the mixed-frame comparison catches a
//! wrong renderer, and t moves fills.
//!
//! To rewrite `goldens-flat.txt` on purpose:
//!
//! ```text
//! SPINEXT_WRITE_GOLDENS_FLAT=1 cargo test --offline -p spinext-cpu --test flat write_goldens_flat -- --ignored
//! ```

use spinext_core::{
    Error, Fill, FillRule, Frame, Path, PreparedFill, RasterId, RasterValue, Renderer, Target,
    TileSize, Transform,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::conformance::SEQUENCE_SEEDS;
use spinext_testkit::flat::{
    self, AdapterCounts, MIXED_SEEDS, WRITE_GOLDENS_FLAT_VAR, prepare_second,
    prepare_second_shifted,
};
use spinext_testkit::generate::{self, Options};
use spinext_testkit::goldens::{self, Content};

/// Every fill of the builtin golden scenes, the corpus scenes (when
/// present) and the sequences of checks 11 and 14's seeds.
fn sample_fills() -> Vec<Fill> {
    let mut scenes = goldens::builtin_scenes();
    if let Some(c) = flat::corpus_scenes() {
        scenes.extend(c.expect("the corpus loads"));
    }
    let mut fills: Vec<Fill> = scenes
        .iter()
        .filter_map(|s| match &s.content {
            Content::Scene(d) => Some(d.fills.values().map(|f| (**f).clone())),
            Content::Prepared { .. } => None,
        })
        .flatten()
        .collect();
    for seed in SEQUENCE_SEEDS {
        for clips in [false, true] {
            let seq = generate::sequence_with(
                seed,
                spinext_testkit::conformance::SEQUENCE_SURFACE,
                24,
                Options { clips },
            );
            for scene in seq.scenes() {
                fills.extend(scene.fills.values().map(|f| (**f).clone()));
            }
        }
    }
    fills
}

/// A thin rectangle 2^−6 by 2^20 path units under diag(2^10, 2^−10):
/// 16 by 1024 px, within G3's range, but ‖M‖_F·h is about 2^29 px, so G7
/// refuses it (ε about 2^0.5 px).
fn budget_fill() -> Fill {
    let mut path = Path::new();
    path.move_to(0.0, 0.0);
    path.line_to(1.0 / 64.0, 0.0);
    path.line_to(1.0 / 64.0, 1048576.0);
    path.line_to(0.0, 1048576.0);
    path.close();
    Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::new(1024.0, 0.0, 0.0, 1.0 / 1024.0),
    }
}

/// The adapter prepares an accepted fill by R19b and a refused one by
/// R19, counting each by kind; the counts reset.
#[test]
fn adapter_falls_back_and_counts() {
    flat::reset_adapter_counts();
    let fill = budget_fill();
    let got = prepare_second(&fill).expect("R19 prepares it");
    assert_eq!(got, spinext_core::prepare(&fill).expect("R19"));
    let mut square = Path::new();
    square.move_to(0.0, 0.0);
    square.line_to(2.0, 0.0);
    square.line_to(2.0, 1.0);
    square.line_to(0.0, 1.0);
    square.close();
    let ok = Fill {
        path: square,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    };
    let second = prepare_second(&ok).expect("R19b prepares it");
    // R19b keeps the closing segment as R19 does; four segments.
    assert_eq!(second.segments.len(), 4);
    let counts = flat::take_adapter_counts();
    let mut want = AdapterCounts {
        second: 1,
        ..AdapterCounts::default()
    };
    want.refused.insert("Budget".to_owned(), 1);
    assert_eq!(counts, want);
    assert_eq!(flat::adapter_counts(), AdapterCounts::default());
}

/// Both adapters equal the reference on every fill of the builtin
/// scenes, the corpus (when present) and the sequences: R19b's segments
/// in order where the reference accepts, R19's output where it declines.
#[test]
fn adapters_equal_the_reference() {
    let fills = sample_fills();
    flat::reset_adapter_counts();
    flat::assert_no_failures("t = 0", &flat::check_adapter(&fills, false));
    let zero = flat::take_adapter_counts();
    flat::assert_no_failures("seeded t", &flat::check_adapter(&fills, true));
    let shifted = flat::take_adapter_counts();
    println!(
        "{} fills; t = 0: {zero:?}; seeded t: {shifted:?}",
        fills.len()
    );
    assert!(zero.second > fills.len() / 2, "{zero:?}");
    assert!(shifted.second > fills.len() / 2, "{shifted:?}");
}

/// t is not vacuous: on most fills R19b accepts, the seeded t gives
/// other segments than t = 0.
#[test]
fn seeded_t_moves_fills() {
    let fills = sample_fills();
    let (mut both, mut moved) = (0, 0);
    for fill in &fills {
        let level = flat::second_level(fill.transform);
        let a = flat::second_reference(fill, level, [0.0, 0.0]);
        let b = flat::second_reference(fill, level, flat::seeded_t(fill));
        if let (Some(a), Some(b)) = (a, b)
            && !a.segments.is_empty()
        {
            both += 1;
            moved += usize::from(a != b);
        }
    }
    println!("{moved} of {both} fills moved by t");
    assert!(both > 0 && moved * 10 > both * 9, "{moved} of {both}");
}

/// Checks 7, 11 and 14 on `cpu` with the adapter, and 11 and 14 with
/// the seeded-t adapter (check 7 cannot take a nonzero t; see
/// `run_r19b_checks`).
#[test]
fn checks_7_11_14_under_r19b() {
    let mut r = CpuRenderer::new();
    let zero = flat::run_r19b_checks(prepare_second, &mut r, true);
    println!("t = 0: {:?}", zero.1);
    flat::assert_r19b_checks("cpu, t = 0", &zero, true);
    let shifted = flat::run_r19b_checks(prepare_second_shifted, &mut r, false);
    println!("seeded t: {:?}", shifted.1);
    flat::assert_r19b_checks("cpu, seeded t", &shifted, false);
}

/// `cpu` matches `goldens-flat.txt` at tile sizes 4, 8 and 16.
#[test]
fn goldens_flat_match() {
    let report = flat::check_goldens_flat(&mut CpuRenderer::new());
    println!("{} scenes compared, corpus {}", report.cases, report.corpus);
    flat::assert_goldens_flat_clean("cpu", &report);
}

/// How the adapter prepares the corpus's fills.
#[test]
fn corpus_counts() {
    match flat::corpus_counts() {
        None => {
            assert!(
                !spinext_testkit::conformance::corpus_required(),
                "the corpus is absent and required"
            );
            eprintln!("SKIPPED: corpus absent");
        }
        Some(c) => {
            let (scenes, counts) = c.expect("the corpus loads");
            println!(
                "corpus: {scenes} scenes, {} fills: {} by R19b, fallbacks {:?} {:?}",
                counts.total(),
                counts.second,
                counts.refused,
                counts.errors
            );
            assert!(counts.second > 0);
        }
    }
}

/// The mixed frames hold both preparations, and on `cpu` against itself
/// they agree (the comparison runs).
#[test]
fn mixed_frames_on_cpu() {
    let m = flat::check_mixed_frames(
        &mut CpuRenderer::new(),
        &mut CpuRenderer::new(),
        &MIXED_SEEDS,
    );
    println!(
        "{} frames, {} R19b fills, {} R19 fills, {} values",
        m.frames, m.second, m.first, m.values
    );
    flat::assert_mixed_clean("cpu", &m);
}

/// `cpu`, with one byte of every render flipped and one pixel added to
/// every raster value.
struct Wrong(CpuRenderer);

impl Renderer for Wrong {
    fn name(&self) -> &str {
        "wrong"
    }
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.0.rasterize(fill)
    }
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.0.release(raster)
    }
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        let mut v = self.0.raster_value(raster)?;
        v.add(0, 0, 1, 1);
        Ok(v)
    }
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.0.render(frame, tile, target)?;
        let bytes = target.as_bytes_mut();
        bytes[bytes.len() / 2] ^= 1;
        Ok(())
    }
}

/// The mixed-frame comparison is not vacuous: a renderer that differs
/// from `cpu` fails every frame at every tile size and every raster
/// value, P1's and P2's included. A comparison of the renderer under
/// test with itself would pass it.
#[test]
fn mixed_frames_catch_a_wrong_renderer() {
    let m = flat::check_mixed_frames(
        &mut Wrong(CpuRenderer::new()),
        &mut CpuRenderer::new(),
        &MIXED_SEEDS,
    );
    let frames = m
        .failures
        .iter()
        .filter(|f| f.contains("frame differs"))
        .count();
    let values = m
        .failures
        .iter()
        .filter(|f| f.contains("value differs"))
        .count();
    assert_eq!(frames, 3 * MIXED_SEEDS.len(), "{:?}", m.failures);
    assert_eq!(values, m.values, "{:?}", m.failures);
}

/// Writes `goldens-flat.txt` from `cpu`. Ignored; refuses unless
/// `SPINEXT_WRITE_GOLDENS_FLAT` is set. Needs the corpus.
#[test]
#[ignore = "writes goldens-flat.txt; set SPINEXT_WRITE_GOLDENS_FLAT=1 and run with --ignored"]
fn write_goldens_flat() {
    assert!(
        std::env::var_os(WRITE_GOLDENS_FLAT_VAR).is_some_and(|v| !v.is_empty()),
        "refusing to write: set {WRITE_GOLDENS_FLAT_VAR}=1"
    );
    let path = flat::write_goldens_flat(&mut CpuRenderer::new()).unwrap_or_else(|e| panic!("{e}"));
    println!("wrote {}", path.display());
}
