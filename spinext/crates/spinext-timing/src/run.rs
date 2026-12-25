// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `spinext-timing run`: one invocation is one run (design/009,
//! "Measurement method"). It appends its row to `DIR/runs.tsv`, its
//! samples to `DIR/samples.tsv` and the names of other processes to
//! `DIR/names.local.tsv` (D-41; git ignores `*.local.tsv`), and rewrites
//! `DIR/summary.tsv` from every run in `DIR`, its header recording the
//! SHA-256 and size of the `samples.tsv` it was computed from (D-47).
//!
//! ```text
//! spinext-timing run --out DIR [--profile v1|v2] [--blocks LIST]
//!     [--size WxH] [--tile 4|8|16] [--period-ms MS] [--samples N]
//!     [--paced-frames N] [--warmup N] [--probe-factor 1|2|4]
//!     [--busy-loop F] [--bench-only KIND [--bench-markers]]
//!     [--image-form] [--cover fill|image|fill-image-form]
//!     [--trace | --trace-discard] [--trace-events N]
//! ```
//!
//! - `--profile`: the thread profile, `v1` (default) or `v2`
//!   ([`Profile`]).
//! - `--blocks`: a comma-separated list of `stages` (the stage set's
//!   units), `paced` (the paced full redraws), `b2b` (the back-to-back
//!   whole-frame blocks, the paced full redraws' frames with no pause),
//!   `prepare` (`spinext_core::prepare` over every fill of a scene, back
//!   to back, CPU only; each unit also runs the same frames with one
//!   `spinext_core::Preparer` held for the block), `damage` (retained renders over the 640 × 400
//!   rectangle, each scene plain and rounded), `typing` (retained renders
//!   of S2's typing steps 1, 15 and 29, each with its own damage; Noto
//!   Sans from the corpus), `bench` (scripted views of Tiger and
//!   Paris-30k at 1280 × 800 and 2048 × 2048 through the demo's frame
//!   builder, [`crate::workloads::bench`]; the scene files are found
//!   through `SPINEXT_BENCH_SCENES`, else the demo's lookup), `churn`
//!   (churn frames of Glyph and Line over the 640 × 400 rectangle,
//!   design/014 step tl0), `xform` (experiment x12b's transform
//!   kernels at 73,709 and 737,090 points), `flat` (the second
//!   preparation, design/016, CPU only: `flatten`, then `place` and its
//!   baseline `prepare-alt`, each of Glyph, Line and Paragraph),
//!   `flat-frame` (whole frames on `cpu` and `simd` with the fills
//!   prepared by `place` and `transform_flat` or by `prepare`,
//!   design/016, CPU only: `frame-flat`, then `frame-prepare`, each of
//!   Glyph, Line and Paragraph), `flat-bench` (the second preparation on
//!   the fills of the demo's zoom frames, D-81, CPU only: `flatten`,
//!   `place`, then `prepare-alt`, each of Tiger and Paris-30k at
//!   1280 × 800 and 2048 × 2048, `{scene}-{W}x{H}`), `bench-tiles`
//!   (the `bench` blocks without markers of move, zoom and on Paris deep
//!   zoom at tile sizes 16, 8 and 4, OQ-41: `bench-tiles:tiger-1280x800`,
//!   ..., `bench-tiles:paris-2048x2048`), `flat-frame-metal` (whole
//!   frames on `metal` in place with the fills prepared by `place` and
//!   `transform_flat` or by `prepare`, D-83 item 2:
//!   `frame-flat-metal:{scene}`, then `frame-prepare-metal:{scene}`, each
//!   of `glyph`, `line`, `paragraph`, `tiger-1280x800`, `paris-1280x800`),
//!   `flat-frame-chains` (the `frame-flat-metal` frame of Tiger and Paris
//!   at 1280 × 800 as is and with the piece capacity forced to one more
//!   chain per view, design/017's experiment before the build, item 3:
//!   `frame-chains-base:{scene}`, `frame-chains-plus1:{scene}`),
//!   `flat-frame-gpu` (design/017 step g5: `frame-flat-metal:{scene}`,
//!   then `frame-prepare-metal:{scene}`, then the same frames drawn
//!   through `FlatRenderer`, `frame-gpuflat-metal:{scene}`, each of
//!   `glyph`, `line`, `paragraph`, `tiger-1280x800`, `paris-1280x800`,
//!   `tiger-2048x2048`, `paris-2048x2048`), `bench-second` (the `bench`
//!   blocks' views without markers and a level crossing, under the
//!   second preparation, design/017 step g7:
//!   `bench-second:tiger-1280x800`, ..., `bench-second:paris-2048x2048`),
//!   `baselines` (the `bench` units' zoom views drawn by `vello_cpu`,
//!   `vello_hybrid` and the compute `vello`, design/009 goal 6, D-90:
//!   `baselines:tiger-1280x800`, ..., `baselines:paris-2048x2048`; only in
//!   a build with `--features baselines`, else an error that says so),
//!   `flush-apart` (design/019 section 8: `bench-second`'s zoom frame of
//!   Tiger at 2048 × 2048 with the flush joined to the render and apart
//!   from it: `flush-apart:tiger-2048x2048`), `bench-paced` (design/019
//!   section 8: `bench`'s and `bench-second`'s zoom frame of Paris at
//!   1280 × 800 paced at 100 ms: `bench-paced:paris-1280x800`),
//!   `image-cover` (design/024 prediction 9: `bench`'s move frame of Paris
//!   under one last instance that covers the surface, `--cover`, with
//!   markers: `image-cover:paris-1280x800`, `image-cover:paris-2048x2048`),
//!   `shared-levels` (design/027 section 5: level crossings and the zoom
//!   frame of Tiger and Paris at 1280 × 800, their stages at the one
//!   setting of shared levels, `shared-levels:tiger-1280x800`,
//!   `shared-levels:paris-1280x800`),
//!   `windows` (a desktop of eight windows, glyph by glyph, one window moved
//!   or one page scrolled: `windows:1280x800`, `windows:3840x2160`) and
//!   `cards` (the demo's cards with shadows, one of them moving, without the
//!   blurred panel, with its blur kept and with it made each frame:
//!   `cards:1920x1080`, `cards:3840x2160`), both only in a build with
//!   `--features app-blocks`, else an error that says so,
//!   or unit names
//!   (`flush`, `render:glyph`,
//!   `render:glyph-rounded`, `stage-paced`, `paced:glyph`, `paced:line`,
//!   `paced:paragraph`, `b2b:glyph`, `b2b:line`, `b2b:paragraph`,
//!   `prepare:glyph`, `prepare:line`, `prepare:paragraph`,
//!   `damage:glyph`, `damage:glyph-rounded`, `damage:line`,
//!   `damage:line-rounded`, `damage:paragraph`,
//!   `damage:paragraph-rounded`, `typing:glyph`, `typing:line`,
//!   `typing:paragraph`, `bench:tiger-1280x800`, `bench:tiger-2048x2048`,
//!   `bench:paris-1280x800`, `bench:paris-2048x2048`, `churn:glyph`,
//!   `churn:line`, `xform:73709`, `xform:737090`, `flatten:glyph`,
//!   `flatten:line`, `flatten:paragraph`, `place:glyph`, `place:line`,
//!   `place:paragraph`, `prepare-alt:glyph`, `prepare-alt:line`,
//!   `prepare-alt:paragraph`, `frame-flat:glyph`, `frame-flat:line`,
//!   `frame-flat:paragraph`, `frame-prepare:glyph`, `frame-prepare:line`,
//!   `frame-prepare:paragraph`, `flatten:tiger-1280x800`, ...,
//!   `prepare-alt:paris-2048x2048`); default
//!   `stages,paced,b2b,prepare` (`damage`, `typing`, `bench`, `churn`,
//!   `xform`, `flat`, `flat-frame`, `flat-bench`, `bench-tiles`,
//!   `flat-frame-metal`, `flat-frame-chains`, `flat-frame-gpu`,
//!   `bench-second`, `baselines`, `flush-apart`, `bench-paced`,
//!   `image-cover`, `shared-levels`, `windows` and `cards` only when named).
//!   The units
//!   run in that order rotated left by the number of runs already in
//!   `runs.tsv`.
//! - `--size` (default `1280x800`) and `--tile` (default 16): every
//!   workload's surface and tile size.
//! - `--period-ms`: the paced full redraw's period, rounded to the period
//!   of the nearest whole rate in Hz: 8.33 (default) gives 120 Hz, 16.7
//!   gives 60 Hz.
//! - `--samples` (default 31): timed samples of a b2b block and of the
//!   stage set's 16.7 ms blocks; `--paced-frames` (default 241) and
//!   `--warmup` (default 120): the paced full redraw's timed and warm-up
//!   frames. Each from 1 to [`MAX_SAMPLES`].
//! - `--probe-factor`: the GPU probe's work factor (default 1).
//! - `--busy-loop F`: a test aid, off by default (design/009, "Testing
//!   plan"): a spin inside the timed region of each timed frame's
//!   CPU-side spans, `F` times the span's own elapsed wall time when the
//!   spin starts, `F` above 0 and at most 0.5
//!   ([`crate::workloads::busy`]). The run's flags gain `busy-loop` and
//!   its `params` item `busy_loop F`.
//! - `--bench-only KIND`: a diagnosis aid, off by default, for profiling
//!   one block: the `bench` units run only the block of frame kind
//!   `KIND` (`move`, `zoom`, `rotate`, `fracpan`, `deep-move`,
//!   `deep-zoom`) without markers, so that with `--samples N` one block
//!   runs for as long as a sampler needs. The `params` item gains
//!   `bench_only KIND`. With `--bench-markers`, refused without
//!   `--bench-only`, that kind's block with markers runs too, before the
//!   other, and the `params` item gains `bench_markers on`. With a unit of
//!   `windows` or `cards` it needs no `--bench-only`: each of their kinds
//!   then has one more block, with markers.
//! - `--image-form` (design/024 prediction 4): every frame of the stage
//!   set's units (`stages`) and of `bench`'s, the frames of the pixel checks
//!   included, is drawn with the image form of `metal`'s composite, which
//!   otherwise draws only frames with an image. Any other unit refuses it.
//!   The `params` item gains `image_form on`, and each block that draws
//!   frames the item `composite_form`.
//! - `--cover C`: what covers the surface in the `image-cover` blocks: one
//!   opaque colour (`fill`, the default), an image of the surface's size
//!   under an opaque paint (`image`), or `fill` drawn with the image form
//!   (`fill-image-form`). Refused without an `image-cover` unit. The
//!   `params` item gains `cover C`.
//! - `--trace` (design/021): the timed frames' slices, recorded and
//!   written to `DIR/run-N.trace.json`, `N` the run's number
//!   ([`crate::trace`]); `--trace-discard`: recorded and drained the same
//!   and nothing written; at most one of the two. The run's flags gain
//!   `traced` and its items `trace`
//!   ([`crate::trace::session::trace_item`]); a directory holds only
//!   traced runs or none. `--trace-events N`: the events a thread's
//!   buffer holds, 1 to [`MAX_TRACE_EVENTS`] (default [`TRACE_EVENTS`]).
//!
//! The run's `corpus` item says where the test kit found the corpus
//! (`compiled` or `environment`, from `SPINEXT_CORPUS`), never the path.
//!
//! `spinext-timing app` takes the same arguments and two of its own
//! ([`parse_app_args`]); it runs the same units in a window ([`execute_app`],
//! `crate::window`), the paced full redraws display-paced and presented,
//! and writes the same files, its row in `runs.tsv` flagged `app` in place
//! of `command-line`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::state::RunState;
use crate::stats::{EstablishedRule, SlowThresholds};
use crate::trace::{MAX_TRACE_EVENTS, TRACE_EVENTS, TraceMode};
use crate::tsv::{
    self, RunRecord, RunsFile, SampleRecord, SamplesFile, SummaryFile, field, read_table,
    write_table,
};
use crate::workloads::{
    self, B2B_FULL_PREFIX, B2B_FULL_UNITS, BASELINES_UNITS, BENCH_PACED_UNITS, BENCH_SECOND_UNITS,
    BlockResult, CARDS_UNITS, CHURN_UNITS, DAMAGE_UNITS, FIRST_HEAVY_UNITS, FLAT_BENCH_UNITS,
    FLAT_FRAME_CHAINS_UNITS, FLAT_FRAME_GPU_UNITS, FLAT_FRAME_METAL_UNITS, FLAT_FRAME_UNITS,
    FLAT_UNITS, FLUSH_APART_UNITS, GAME_UNITS, IMAGE_COVER_UNITS, PACED_FULL_PREFIX, PACED_UNITS,
    PREPARE_UNITS, Params, Profile, SHARED_LEVELS_UNITS, STAGE_UNITS, TEXT_BASELINES_UNITS,
    TEXT_UNITS, TILE_COPY_UNITS, TYPING_UNITS, Unit, WINDOWS_UNITS, XFORM_UNITS,
    bench::{BENCH_TILES_UNITS, BENCH_UNITS, BenchKind, Cover},
};

/// The most samples or frames a block may be given: every block's
/// number of frames is fixed and bounded.
pub const MAX_SAMPLES: usize = 10_000;

/// The options without a value that `compare` gives to both builds' runs.
pub const SWITCHES: [&str; 2] = ["--image-form", "--bench-markers"];

/// The arguments of one run.
#[derive(Clone, Debug, PartialEq)]
pub struct RunArgs {
    /// The output directory.
    pub out: PathBuf,
    /// The thread profile.
    pub profile: Profile,
    /// The units selected, in their unrotated order.
    pub units: Vec<Unit>,
    /// The workloads' parameters.
    pub params: Params,
}

fn unit_by_name(name: &str) -> Option<Unit> {
    STAGE_UNITS
        .iter()
        .chain(&PACED_UNITS)
        .chain(&B2B_FULL_UNITS)
        .chain(&PREPARE_UNITS)
        .chain(&DAMAGE_UNITS)
        .chain(&TYPING_UNITS)
        .chain(&BENCH_UNITS)
        .chain(&CHURN_UNITS)
        .chain(&XFORM_UNITS)
        .chain(&FLAT_UNITS)
        .chain(&FLAT_FRAME_UNITS)
        .chain(&FLAT_BENCH_UNITS)
        .chain(&BENCH_TILES_UNITS)
        .chain(&FLAT_FRAME_METAL_UNITS)
        .chain(&FLAT_FRAME_CHAINS_UNITS)
        .chain(&FLAT_FRAME_GPU_UNITS)
        .chain(&BENCH_SECOND_UNITS)
        .chain(&BASELINES_UNITS)
        .chain(&TILE_COPY_UNITS)
        .chain(&TEXT_UNITS)
        .chain(&TEXT_BASELINES_UNITS)
        .chain(&FIRST_HEAVY_UNITS)
        .chain(&GAME_UNITS)
        .chain(&WINDOWS_UNITS)
        .chain(&CARDS_UNITS)
        .chain(&FLUSH_APART_UNITS)
        .chain(&BENCH_PACED_UNITS)
        .chain(&IMAGE_COVER_UNITS)
        .chain(&SHARED_LEVELS_UNITS)
        .copied()
        .find(|u| u.name() == name)
}

/// The `baselines` units in a build with the feature `baselines`; in one
/// without, [`workloads::BASELINES_NEEDS_FEATURE`].
fn baselines_units() -> Result<[Unit; 4], String> {
    if cfg!(feature = "baselines") {
        Ok(BASELINES_UNITS)
    } else {
        Err(workloads::BASELINES_NEEDS_FEATURE.to_string())
    }
}

/// The `tile-copy` units in a build with the feature `app-blocks`; in one
/// without, an error that says to build with `--features app-blocks`
/// (design/020 section 1).
fn tile_copy_units() -> Result<[Unit; 1], String> {
    if cfg!(feature = "app-blocks") {
        Ok(TILE_COPY_UNITS)
    } else {
        Err(workloads::TILE_COPY_NEEDS_FEATURE.to_string())
    }
}

/// The `text` units in a build with the feature `app-blocks`; in one
/// without, [`workloads::TEXT_NEEDS_FEATURE`] (design/020 section 1).
fn text_units() -> Result<[Unit; 4], String> {
    if cfg!(feature = "app-blocks") {
        Ok(TEXT_UNITS)
    } else {
        Err(workloads::TEXT_NEEDS_FEATURE.to_string())
    }
}

/// The `text-baselines` units in a build with the features `app-blocks`
/// and `baselines`; in one without both,
/// [`workloads::TEXT_BASELINES_NEEDS_FEATURES`] (design/020 section 1).
fn text_baselines_units() -> Result<[Unit; 4], String> {
    if cfg!(all(feature = "app-blocks", feature = "baselines")) {
        Ok(TEXT_BASELINES_UNITS)
    } else {
        Err(workloads::TEXT_BASELINES_NEEDS_FEATURES.to_string())
    }
}

/// The `first-heavy` units in a build with the feature `app-blocks`; in
/// one without, [`workloads::FIRST_HEAVY_NEEDS_FEATURE`] (design/020
/// section 1).
fn first_heavy_units() -> Result<[Unit; 3], String> {
    if cfg!(feature = "app-blocks") {
        Ok(FIRST_HEAVY_UNITS)
    } else {
        Err(workloads::FIRST_HEAVY_NEEDS_FEATURE.to_string())
    }
}

/// The `game` units in a build with the feature `app-blocks`; in one
/// without, [`workloads::GAME_NEEDS_FEATURE`] (design/020 section 1).
fn game_units() -> Result<[Unit; 5], String> {
    if cfg!(feature = "app-blocks") {
        Ok(GAME_UNITS)
    } else {
        Err(workloads::GAME_NEEDS_FEATURE.to_string())
    }
}

/// The `windows` units in a build with the feature `app-blocks`; in one
/// without, [`workloads::WINDOWS_NEEDS_FEATURE`].
fn windows_units() -> Result<[Unit; 2], String> {
    if cfg!(feature = "app-blocks") {
        Ok(WINDOWS_UNITS)
    } else {
        Err(workloads::WINDOWS_NEEDS_FEATURE.to_string())
    }
}

/// The `cards` units in a build with the feature `app-blocks`; in one
/// without, [`workloads::CARDS_NEEDS_FEATURE`].
fn cards_units() -> Result<[Unit; 2], String> {
    if cfg!(feature = "app-blocks") {
        Ok(CARDS_UNITS)
    } else {
        Err(workloads::CARDS_NEEDS_FEATURE.to_string())
    }
}

/// Refuses `--bench-markers`, `--cover` and `--image-form` where they would
/// be recorded in the run's `params` and change nothing.
fn check_image_options(p: &Params, units: &[Unit]) -> Result<(), String> {
    let sampled_on_ask = |u: &Unit| matches!(u, Unit::Windows(_) | Unit::Cards(_));
    if p.bench_markers && p.bench_only.is_none() && !units.iter().any(sampled_on_ask) {
        return Err(
            "--bench-markers needs --bench-only KIND, or a unit of windows or cards: without \
             either, bench's units run both blocks anyway"
                .into(),
        );
    }
    if p.cover.is_some() && !units.iter().any(|u| matches!(u, Unit::ImageCover(_))) {
        return Err("--cover needs an image-cover unit in --blocks".into());
    }
    match units.iter().find(|u| !u.takes_image_form()) {
        Some(u) if p.image_form => Err(format!(
            "--image-form: {} does not take it (the units of stages and bench do; image-cover \
             has --cover {})",
            u.name(),
            Cover::FillImageForm.name()
        )),
        _ => Ok(()),
    }
}

fn count(v: &str, flag: &str) -> Result<usize, String> {
    let n: usize = v
        .parse()
        .map_err(|_| format!("{flag}: not a count: {v:?}"))?;
    if n == 0 || n > MAX_SAMPLES {
        return Err(format!("{flag}: {n} is not within 1 to {MAX_SAMPLES}"));
    }
    Ok(n)
}

/// The period of the whole rate in Hz nearest `1000 / ms`, nanoseconds,
/// rounded to the nearest nanosecond; `None` outside 1 to 1000 Hz.
///
/// ```
/// use spinext_timing::run::period_ns_of_ms;
/// assert_eq!(period_ns_of_ms(8.33), Some(8_333_333));
/// assert_eq!(period_ns_of_ms(16.7), Some(16_666_667));
/// ```
pub fn period_ns_of_ms(ms: f64) -> Option<u64> {
    let hz = (1000.0 / ms).round();
    if !(1.0..=1000.0).contains(&hz) {
        return None;
    }
    Some((1e9 / hz).round() as u64)
}

/// Parses `run`'s arguments (those after `run`), as the module says.
///
/// ```
/// use spinext_timing::run::parse_run_args;
/// let a = parse_run_args(&["--out".into(), "d".into(), "--blocks".into(), "paced:line".into()]).unwrap();
/// assert_eq!(a.units.len(), 1);
/// assert_eq!(a.params.paced_frames, 241);
/// ```
pub fn parse_run_args(args: &[String]) -> Result<RunArgs, String> {
    let mut out = None;
    let mut profile = Profile::V1;
    let mut units: Vec<Unit> = STAGE_UNITS
        .iter()
        .chain(&PACED_UNITS)
        .chain(&B2B_FULL_UNITS)
        .chain(&PREPARE_UNITS)
        .copied()
        .collect();
    let mut p = Params::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || {
            it.next()
                .map(String::as_str)
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--profile" => {
                let v = value()?;
                profile = Profile::parse(v).ok_or_else(|| format!("--profile: {v:?}"))?;
            }
            "--blocks" => {
                units.clear();
                for name in value()?.split(',') {
                    match name {
                        "stages" => units.extend(STAGE_UNITS),
                        "paced" => units.extend(PACED_UNITS),
                        "b2b" => units.extend(B2B_FULL_UNITS),
                        "prepare" => units.extend(PREPARE_UNITS),
                        "damage" => units.extend(DAMAGE_UNITS),
                        "typing" => units.extend(TYPING_UNITS),
                        "bench" => units.extend(BENCH_UNITS),
                        "churn" => units.extend(CHURN_UNITS),
                        "xform" => units.extend(XFORM_UNITS),
                        "flat" => units.extend(FLAT_UNITS),
                        "flat-frame" => units.extend(FLAT_FRAME_UNITS),
                        "flat-bench" => units.extend(FLAT_BENCH_UNITS),
                        "bench-tiles" => units.extend(BENCH_TILES_UNITS),
                        "flat-frame-metal" => units.extend(FLAT_FRAME_METAL_UNITS),
                        "flat-frame-chains" => units.extend(FLAT_FRAME_CHAINS_UNITS),
                        "flat-frame-gpu" => units.extend(FLAT_FRAME_GPU_UNITS),
                        "bench-second" => units.extend(BENCH_SECOND_UNITS),
                        "flush-apart" => units.extend(FLUSH_APART_UNITS),
                        "bench-paced" => units.extend(BENCH_PACED_UNITS),
                        "image-cover" => units.extend(IMAGE_COVER_UNITS),
                        "shared-levels" => units.extend(SHARED_LEVELS_UNITS),
                        "baselines" => units.extend(baselines_units()?),
                        // The group's name is its one unit's name too.
                        "tile-copy" => units.extend(tile_copy_units()?),
                        "text" => units.extend(text_units()?),
                        "text-baselines" => units.extend(text_baselines_units()?),
                        "first-heavy" => units.extend(first_heavy_units()?),
                        n if n.starts_with("first-heavy:") => {
                            first_heavy_units()?;
                            units.push(unit_by_name(n).ok_or_else(|| format!("no block {n:?}"))?)
                        }
                        "game" => units.extend(game_units()?),
                        n if n.starts_with("game:") => {
                            game_units()?;
                            units.push(unit_by_name(n).ok_or_else(|| format!("no block {n:?}"))?)
                        }
                        "windows" => units.extend(windows_units()?),
                        n if n.starts_with("windows:") => {
                            windows_units()?;
                            units.push(unit_by_name(n).ok_or_else(|| format!("no block {n:?}"))?)
                        }
                        "cards" => units.extend(cards_units()?),
                        n if n.starts_with("cards:") => {
                            cards_units()?;
                            units.push(unit_by_name(n).ok_or_else(|| format!("no block {n:?}"))?)
                        }
                        n if n.starts_with("text-baselines:") => {
                            text_baselines_units()?;
                            units.push(unit_by_name(n).ok_or_else(|| format!("no block {n:?}"))?)
                        }
                        n if n.starts_with("text:") => {
                            text_units()?;
                            units.push(unit_by_name(n).ok_or_else(|| format!("no block {n:?}"))?)
                        }
                        n if n.starts_with("baselines:") => {
                            baselines_units()?;
                            units.push(unit_by_name(n).ok_or_else(|| format!("no block {n:?}"))?)
                        }
                        n => units.push(unit_by_name(n).ok_or_else(|| format!("no block {n:?}"))?),
                    }
                }
            }
            "--size" => {
                let v = value()?;
                let (w, h) = v
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .ok_or_else(|| format!("--size: {v:?} is not WxH"))?;
                if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {
                    return Err(format!("--size: {v} out of range"));
                }
                (p.width, p.height) = (w, h);
            }
            "--tile" => {
                p.tile = match value()? {
                    "4" => 4,
                    "8" => 8,
                    "16" => 16,
                    v => return Err(format!("--tile: {v:?} (4, 8 or 16)")),
                }
            }
            "--period-ms" => {
                let v = value()?;
                p.period_ns = v
                    .parse()
                    .ok()
                    .and_then(period_ns_of_ms)
                    .ok_or_else(|| format!("--period-ms: {v:?}"))?;
            }
            "--samples" => p.b2b_samples = count(value()?, flag)?,
            "--paced-frames" => p.paced_frames = count(value()?, flag)?,
            "--warmup" => p.paced_warmup = count(value()?, flag)?,
            "--probe-factor" => {
                p.probe_factor = match value()? {
                    "1" => 1,
                    "2" => 2,
                    "4" => 4,
                    v => return Err(format!("--probe-factor: {v:?} (1, 2 or 4)")),
                }
            }
            "--busy-loop" => {
                let v = value()?;
                p.busy_fraction = v
                    .parse()
                    .ok()
                    .filter(|f: &f64| *f > 0.0 && *f <= workloads::busy::MAX_FRACTION)
                    .ok_or_else(|| {
                        format!(
                            "--busy-loop: {v:?} (above 0, at most {})",
                            workloads::busy::MAX_FRACTION
                        )
                    })?;
            }
            "--bench-only" => {
                let v = value()?;
                p.bench_only = Some(BenchKind::parse(v).ok_or_else(|| {
                    format!(
                        "--bench-only: {v:?} (one of {})",
                        BenchKind::ALL.map(BenchKind::name).join(", ")
                    )
                })?);
            }
            "--bench-markers" => p.bench_markers = true,
            "--image-form" => p.image_form = true,
            "--cover" => {
                let v = value()?;
                p.cover = Some(Cover::parse(v).ok_or_else(|| {
                    format!(
                        "--cover: {v:?} (one of {})",
                        Cover::ALL.map(Cover::name).join(", ")
                    )
                })?);
            }
            "--trace" | "--trace-discard" => {
                if p.trace != TraceMode::Off {
                    return Err("--trace and --trace-discard: at most one, once".into());
                }
                p.trace = match flag.as_str() {
                    "--trace" => TraceMode::Write,
                    _ => TraceMode::Discard,
                };
            }
            "--trace-events" => {
                let v = value()?;
                p.trace_events = v
                    .parse()
                    .ok()
                    .filter(|n| (1..=MAX_TRACE_EVENTS).contains(n))
                    .ok_or_else(|| {
                        format!(
                            "--trace-events: {v:?} (1 to {MAX_TRACE_EVENTS}, default {TRACE_EVENTS})"
                        )
                    })?;
            }
            f => return Err(format!("unknown argument {f:?}")),
        }
    }
    check_image_options(&p, &units)?;
    Ok(RunArgs {
        out: out.ok_or("--out DIR is required")?,
        profile,
        units,
        params: p,
    })
}

/// The arguments of the `app` subcommand: `run`'s, then its own.
#[derive(Clone, Debug, PartialEq)]
pub struct AppArgs {
    /// The run's arguments, as `run` takes them.
    pub run: RunArgs,
    /// `--readback`: the layer's `framebufferOnly` NO, and the first
    /// presented frame read back and compared with `cpu`'s pixels with red
    /// and blue swapped. Off by default.
    pub readback: bool,
    /// `--timeout-s N`: the process exits after this long whatever it is
    /// doing (a watchdog thread). Default [`APP_TIMEOUT_S`] seconds, at
    /// most [`APP_TIMEOUT_MAX_S`].
    pub timeout: Duration,
}

/// The app's default timeout, seconds.
pub const APP_TIMEOUT_S: u64 = 120;
/// The app's longest timeout, seconds.
pub const APP_TIMEOUT_MAX_S: u64 = 3600;

/// Parses `app`'s arguments (those after `app`): `--readback` and
/// `--timeout-s N` (1 to [`APP_TIMEOUT_MAX_S`]) anywhere, the rest as
/// [`parse_run_args`] does.
///
/// ```
/// use spinext_timing::run::parse_app_args;
/// let a = parse_app_args(&["--out".into(), "d".into(), "--readback".into()]).unwrap();
/// assert!(a.readback);
/// assert_eq!(a.timeout.as_secs(), 120);
/// ```
pub fn parse_app_args(args: &[String]) -> Result<AppArgs, String> {
    let mut rest = Vec::new();
    let mut readback = false;
    let mut timeout = Duration::from_secs(APP_TIMEOUT_S);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--readback" => readback = true,
            "--timeout-s" => {
                let v = it.next().ok_or("--timeout-s needs a value")?;
                let n: u64 = v
                    .parse()
                    .map_err(|_| format!("--timeout-s: not a count: {v:?}"))?;
                if n == 0 || n > APP_TIMEOUT_MAX_S {
                    return Err(format!(
                        "--timeout-s: {n} is not within 1 to {APP_TIMEOUT_MAX_S}"
                    ));
                }
                timeout = Duration::from_secs(n);
            }
            _ => rest.push(a.clone()),
        }
    }
    Ok(AppArgs {
        run: parse_run_args(&rest)?,
        readback,
        timeout,
    })
}

/// The `runs.tsv` items of a block's items: `{block}::{name}`.
pub fn block_items(b: &BlockResult) -> Vec<(String, String)> {
    b.items
        .iter()
        .map(|(k, v)| (format!("{}::{k}", b.name), v.clone()))
        .collect()
}

/// The per-run items read again at the run's end, written as
/// `end_{name}`.
pub const END_ITEMS: [&str; 9] = [
    "load_average",
    "thermal_state",
    "thermal_warnings",
    "low_power_mode",
    "power_mode",
    "power_source",
    "frontmost_is_harness",
    "gpu_client_count",
    "gpu_utilization_pct",
];

/// The run's flags from its start state: `command-line`, then
/// `dirty-tree` when the tree had uncommitted changes, `not-ac-power`
/// when the power source is not `AC Power`, `power-mode-not-high` when
/// `power_mode` is not 2 (high), each separated by a space.
pub fn run_flags(items: &[(String, String)]) -> String {
    let get = |k: &str| items.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let mut f = vec!["command-line"];
    if get("dirty") == Some("true") {
        f.push("dirty-tree");
    }
    if get("power_source") != Some("AC Power") {
        f.push("not-ac-power");
    }
    if !get("power_mode").is_some_and(|m| m.starts_with("2 ")) {
        f.push("power-mode-not-high");
    }
    f.join(" ")
}

/// The `names.local.tsv` rows of a state read at `when` (`start` or
/// `end`): `run`, `when`, `item`, `value`, from [`RunState::names`].
pub fn name_rows(run: u32, when: &str, state: &RunState) -> Vec<Vec<String>> {
    state
        .names()
        .into_iter()
        .map(|(k, v)| vec![field(run), field(when), field(k), field(v)])
        .collect()
}

/// The columns of `names.local.tsv`.
pub const NAME_COLUMNS: [&str; 4] = ["run", "when", "item", "value"];

fn read_file<T>(
    path: &Path,
    read: impl FnOnce(std::io::BufReader<std::fs::File>) -> Result<T, tsv::TsvError>,
) -> Result<Option<T>, String> {
    match std::fs::File::open(path) {
        Ok(f) => read(std::io::BufReader::new(f))
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write_file(
    path: &Path,
    write: impl FnOnce(&mut Vec<u8>) -> std::io::Result<()>,
) -> Result<(), String> {
    let mut bytes = Vec::new();
    write(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The summary of `samples` (every run in the directory): the rows of
/// [`workloads::summarize`] and a header with the method's parameters
/// and the number of runs.
pub fn summary_file(samples: &[SampleRecord], runs: usize) -> SummaryFile {
    let slow = SlowThresholds::default();
    let mut header = vec![
        (
            String::new(),
            "spinext-timing run: per block row, over the runs in this directory (design/009)"
                .into(),
        ),
        ("runs".into(), runs.to_string()),
        (
            "single_run".into(),
            "a row with runs = 1 is one run's value, not a reported figure".into(),
        ),
        (
            "units".into(),
            "microseconds; rows named *_share are fractions".into(),
        ),
    ];
    header.extend(tsv::method_params(&slow, &EstablishedRule::default()));
    SummaryFile {
        header,
        rows: workloads::summarize(samples, &slow),
    }
}

/// What [`execute`] reports.
pub struct Report {
    /// The run's number in the directory.
    pub run: u32,
    /// The blocks run.
    pub blocks: usize,
    /// Rows written to `samples.tsv`.
    pub samples: usize,
    /// Lines for the terminal: per paced block, its missed frames and
    /// probe slots (and display-paced, the display's period); in the
    /// window, the readback, frontmost and occlusion items; then the gap
    /// between paced and back-to-back frames from the summary written
    /// ([`gap_lines`]). No process name but the harness's.
    pub lines: Vec<String>,
    /// With `--readback`, whether the presented frame equalled `cpu`'s
    /// with red and blue swapped.
    pub readback: Option<bool>,
}

/// Writes one finished run's files into `out`: appends `record` to
/// `runs.tsv`, `samples` to `samples.tsv` and `names` (rows of
/// [`NAME_COLUMNS`]) to `names.local.tsv`, each made with a header if
/// new, and rewrites `summary.tsv` from every sample in `samples.tsv`:
/// [`summary_file`]'s header followed by `samples_sha256` and
/// `samples_bytes`, the SHA-256 and size of `samples.tsv` as written
/// ([`crate::checksum`], D-47). `timebase` (`numer/denom`) goes into a new `samples.tsv`'s header.
/// Returns the summary written.
pub fn write_run(
    out: &Path,
    record: RunRecord,
    samples: Vec<SampleRecord>,
    names: Vec<Vec<String>>,
    timebase: String,
) -> Result<SummaryFile, String> {
    let runs_path = out.join("runs.tsv");
    let mut runs = read_file(&runs_path, RunsFile::read)?.unwrap_or_else(|| RunsFile {
        header: vec![(
            String::new(),
            "spinext-timing run: one row per run (design/009); items as RunState::items \
                 documents, `end_` items read again at the run's end, `{block}::{item}` items per \
                 block; no process name but the harness's (D-41)"
                .into(),
        )],
        runs: Vec::new(),
    });
    runs.runs.push(record);
    write_file(&runs_path, |w| runs.write(w))?;

    let samples_path = out.join("samples.tsv");
    let mut file = read_file(&samples_path, SamplesFile::read)?.unwrap_or_else(|| SamplesFile {
        header: vec![
            (
                String::new(),
                "spinext-timing run: one row per sample (design/009); value_us microseconds; \
                 wall_start and wall_end Mach ticks; gpu_start_s and gpu_end_s host seconds; \
                 probe_* rows are calibration probes, not samples"
                    .into(),
            ),
            ("timebase".into(), timebase),
        ],
        samples: Vec::new(),
    });
    file.samples.extend(samples);
    write_file(&samples_path, |w| file.write(w))?;

    let names_path = out.join("names.local.tsv");
    let mut table = read_file(&names_path, read_table)?.unwrap_or_default();
    if table.columns.is_empty() {
        table.header = vec![(
            String::new(),
            "process names per run (D-41): local to this machine, never committed".into(),
        )];
    }
    table.rows.extend(names);
    write_file(&names_path, |w| {
        write_table(w, &table.header, &NAME_COLUMNS, &table.rows)
    })?;

    let mut summary = summary_file(&file.samples, runs.runs.len());
    summary
        .header
        .extend(crate::checksum::checksum_file(&samples_path)?.header_pairs("samples"));
    write_file(&out.join("summary.tsv"), |w| summary.write(w))?;
    Ok(summary)
}

/// The rows a gap line divides: whole-frame wall time and GPU time.
pub const GAP_ROWS: [&str; 2] = ["frame_wall", "gpu_cb"];

/// The gap between paced and back-to-back frames (design/009, Goal 2), as
/// lines printed after a run: for each paced full-redraw block of
/// `summary` (block `paced-full/{scene}/...`) whose scene has a
/// back-to-back whole-frame block (`b2b-full/{scene}/...`), in the order
/// first seen, one line
///
/// `gap paced over b2b, SCENE (CADENCE): frame_wall P / B us = R, gpu_cb
/// P / B us = R; FROM`
///
/// with `P` and `B` the two blocks' medians of run medians (one decimal),
/// `R` their ratio (three decimals, `-` when `B` is not above 0, the row
/// left out when either block lacks it), `CADENCE` the paced block's name
/// after its last `; `, and `FROM` `one run's value` when a row of either
/// block has one run, else `medians of N runs` (`N` the fewest runs of
/// those rows). A pure function.
///
/// ```
/// use spinext_timing::run::gap_lines;
/// use spinext_timing::tsv::{SummaryFile, SummaryRecord};
/// let r = |block: &str, row: &str, m| SummaryRecord { block: block.into(), row: row.into(),
///     runs: 1, median_us: m, q1_us: m, q3_us: m, pooled_median_us: m, slow_share: None,
///     e_start_share: None, p_cpu_share: None };
/// let f = SummaryFile { header: vec![], rows: vec![
///     r("paced-full/line/x; 8.33ms", "frame_wall", 6000.0),
///     r("paced-full/line/x; 8.33ms", "gpu_cb", 4000.0),
///     r("b2b-full/line/x; back to back", "frame_wall", 2000.0),
///     r("b2b-full/line/x; back to back", "gpu_cb", 1600.0)] };
/// assert_eq!(gap_lines(&f), vec!["gap paced over b2b, line (8.33ms): frame_wall 6000.0 / \
///     2000.0 us = 3.000, gpu_cb 4000.0 / 1600.0 us = 2.500; one run's value"]);
/// ```
pub fn gap_lines(summary: &SummaryFile) -> Vec<String> {
    let scene = |block: &str, prefix: &str| -> Option<String> {
        let rest = block.strip_prefix(prefix)?;
        Some(rest.split_once('/')?.0.to_string())
    };
    let row = |block: &str, row: &str| {
        summary
            .rows
            .iter()
            .find(|r| r.block == block && r.row == row)
    };
    let mut paced: Vec<&str> = Vec::new();
    for r in &summary.rows {
        if r.block.starts_with(PACED_FULL_PREFIX) && !paced.contains(&r.block.as_str()) {
            paced.push(&r.block);
        }
    }
    let mut lines = Vec::new();
    for p in paced {
        let Some(s) = scene(p, PACED_FULL_PREFIX) else {
            continue;
        };
        let Some(b) = summary
            .rows
            .iter()
            .map(|r| r.block.as_str())
            .find(|b| scene(b, B2B_FULL_PREFIX).as_deref() == Some(s.as_str()))
        else {
            continue;
        };
        let mut parts = Vec::new();
        let mut fewest = u32::MAX;
        for name in GAP_ROWS {
            let (Some(rp), Some(rb)) = (row(p, name), row(b, name)) else {
                continue;
            };
            fewest = fewest.min(rp.runs).min(rb.runs);
            let ratio = if rb.median_us > 0.0 {
                format!("{:.3}", rp.median_us / rb.median_us)
            } else {
                "-".into()
            };
            parts.push(format!(
                "{name} {:.1} / {:.1} us = {ratio}",
                rp.median_us, rb.median_us
            ));
        }
        if parts.is_empty() {
            continue;
        }
        let cadence = p.rsplit_once("; ").map_or(p, |(_, c)| c);
        let from = if fewest <= 1 {
            "one run's value".to_string()
        } else {
            format!("medians of {fewest} runs")
        };
        lines.push(format!(
            "gap paced over b2b, {s} ({cadence}): {}; {from}",
            parts.join(", ")
        ));
    }
    lines
}

/// The run's `params` item in `runs.tsv`: the surface, tile, period,
/// sample counts and probe settings, then `busy_loop F`,
/// `bench_only KIND`, `bench_markers on`, `image_form on` and `cover C`
/// when set. [`Params::rotation`] is not in it (design/020 section 1), so
/// no existing table's header changes.
pub fn params_item(p: &Params) -> String {
    let mut params = format!(
        "size {}x{} tile {} period_ns {} samples {} paced_frames {} warmup {} probe_every {} \
         probe_factor {}",
        p.width,
        p.height,
        p.tile,
        p.period_ns,
        p.b2b_samples,
        p.paced_frames,
        p.paced_warmup,
        p.probe_every,
        p.probe_factor
    );
    if p.busy_fraction > 0.0 {
        params.push_str(&format!(" busy_loop {}", p.busy_fraction));
    }
    if let Some(k) = p.bench_only {
        params.push_str(&format!(" bench_only {}", k.name()));
    }
    if p.bench_markers {
        params.push_str(" bench_markers on");
    }
    if p.image_form {
        params.push_str(" image_form on");
    }
    if let Some(c) = p.cover {
        params.push_str(&format!(" cover {}", c.name()));
    }
    params
}

/// The parameters a run's units are given: `params` with
/// [`Params::rotation`] set to `earlier_runs`, the runs already in the
/// output directory's `runs.tsv` (the value [`workloads::rotated`]
/// takes; design/020 section 1). Every other field is `params`'.
///
/// READING: the design names the field and its value, not this helper.
pub fn run_params(params: &Params, earlier_runs: usize) -> Params {
    Params {
        rotation: earlier_runs,
        ..*params
    }
}

/// Runs one run as `args` says and writes its files. Stops at the first
/// error (a frame whose pixels differ from `cpu`'s names its block),
/// writing nothing.
#[cfg(target_os = "macos")]
pub fn execute(args: &RunArgs) -> Result<Report, String> {
    execute_on(args, "command-line", |units, params, profile, period| {
        std::thread::Builder::new()
            .name("spinext-timing-measure".into())
            .spawn(move || workloads::run_units(&units, &params, profile, period))
            .map_err(|e| format!("the measuring thread: {e}"))?
            .join()
            .map_err(|_| "the measuring thread panicked".to_string())?
    })
}

/// Runs one run in the window as `args` says and writes its files, as
/// [`execute`] does; on the main thread. A readback that differs is
/// written and reported ([`Report::readback`]), not an error.
#[cfg(target_os = "macos")]
pub fn execute_app(args: &AppArgs) -> Result<Report, String> {
    let readback = args.readback;
    execute_on(&args.run, "app", move |units, params, profile, period| {
        crate::window::run_window(units, params, profile, period, readback)
    })
}

/// One run on a host: `measure` runs the units on the measuring thread
/// (the display's period given for the b2b blocks' profile) and returns
/// what it observed; `host` replaces `command-line` in the run's flags.
#[cfg(target_os = "macos")]
fn execute_on(
    args: &RunArgs,
    host: &str,
    measure: impl FnOnce(
        Vec<Unit>,
        workloads::Params,
        Profile,
        u64,
    ) -> Result<workloads::RunOutput, String>,
) -> Result<Report, String> {
    use crate::profile::{self, ACTIVITY_USER_INTERACTIVE, Activity};
    use crate::state::ReadOptions;
    use crate::trace::session;

    std::fs::create_dir_all(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    let earlier = read_file(&args.out.join("runs.tsv"), RunsFile::read)?;
    let earlier_runs = earlier.as_ref().map_or(0, |f| f.runs.len());
    let run = earlier
        .as_ref()
        .and_then(|f| f.runs.iter().map(|r| r.run).max())
        .unwrap_or(0)
        + 1;
    let traced = args.params.trace != TraceMode::Off;
    if let Some(f) = &earlier {
        session::check_directory(&f.runs, traced)
            .map_err(|e| format!("{}: {e}", args.out.display()))?;
    }
    let units = workloads::rotated(&args.units, earlier_runs);

    // The state before any GPU work of the harness's.
    let start = RunState::read(&ReadOptions::default());
    let display_period_ns = start
        .display_refresh_hz
        .as_ref()
        .ok()
        .filter(|hz| **hz > 0.0)
        .map_or(8_333_333, |hz| (1e9 / hz).round() as u64);
    let core_map = start.core_map.clone().ok();
    let tb = profile::timebase().map_err(|e| e.to_string())?;

    let reason = format!("spinext-timing run {}", std::process::id());
    let activity = match args.profile {
        Profile::V2 => Some(Activity::begin(ACTIVITY_USER_INTERACTIVE, &reason)),
        Profile::V1 => None,
    };
    let measured = measure(
        units.clone(),
        run_params(&args.params, earlier_runs),
        args.profile,
        display_period_ns,
    );
    let mut run_items: Vec<(String, String)> = Vec::new();
    if let Some(a) = activity {
        let found = profile::activity_assertions();
        run_items.push((
            "activity".into(),
            match (&a, &found) {
                (Ok(a), Ok(v)) => format!(
                    "options 0x{:x}; {} assertion(s) named for it",
                    a.options(),
                    v.iter().filter(|l| l.contains(&reason)).count()
                ),
                (Err(e), _) | (_, Err(e)) => e.to_string(),
            },
        ));
        if let Ok(a) = a {
            a.end();
        }
    }
    let output = measured?;
    let end = RunState::read(&ReadOptions {
        gpu_samples: 1,
        gpu_interval: std::time::Duration::ZERO,
    });

    // runs.tsv.
    let start_items = start.items();
    let mut flags = run_flags(&start_items).replacen("command-line", host, 1);
    if args.params.busy_fraction > 0.0 {
        flags.push_str(" busy-loop");
    }
    if traced {
        flags.push(' ');
        flags.push_str(session::TRACED_FLAG);
    }
    for f in &output.flags {
        flags.push(' ');
        flags.push_str(f);
    }
    let mut items: Vec<(String, String)> = start_items;
    let end_items = end.items();
    items.extend(
        end_items
            .into_iter()
            .filter(|(k, _)| END_ITEMS.contains(&k.as_str()))
            .map(|(k, v)| (format!("end_{k}"), v)),
    );
    items.push(("host".into(), host.into()));
    items.push(("profile".into(), args.profile.name().into()));
    items.push((
        "units".into(),
        units.iter().map(|u| u.name()).collect::<Vec<_>>().join(" "),
    ));
    let params = params_item(&args.params);
    items.push(("params".into(), params.clone()));
    items.push((
        "corpus".into(),
        spinext_testkit::corpus::corpus_root().1.name().into(),
    ));
    items.push(("display_period_ns".into(), display_period_ns.to_string()));
    items.extend(run_items);
    items.extend(output.items.iter().cloned());
    let mut samples = Vec::new();
    let mut lines = Vec::new();
    for b in &output.blocks {
        items.extend(block_items(b));
        samples.extend(workloads::frame_records(
            run,
            &b.name,
            &b.frames,
            core_map.as_ref(),
        ));
        samples.extend(workloads::probe_records(run, &b.name, &b.probes, tb));
        if let Some((_, m)) = b.items.iter().find(|(k, _)| k == "missed_frames") {
            let get = |name: &str| {
                b.items
                    .iter()
                    .find(|(k, _)| k == name)
                    .map_or("-", |(_, v)| v.as_str())
            };
            let mut line = format!(
                "{}: missed frames {m}, probe slots {}, probes run {}, probes deferred {}",
                b.name,
                get("probe_slots"),
                get("probes_run"),
                get("probes_deferred")
            );
            if get("display_period_median_us") != "-" {
                line.push_str(&format!(
                    ", display period median {} us, updates {}, late {}, skipped slots {}",
                    get("display_period_median_us"),
                    get("display_updates"),
                    get("late_updates"),
                    get("skipped_slots")
                ));
            }
            lines.push(line);
        }
    }
    for key in [
        "readback",
        "display_period_measured_us",
        "frontmost_throughout",
        "frontmost_not_harness",
        "occluded_during_run",
        "occlusion_changes",
    ] {
        if let Some((_, v)) = output.items.iter().find(|(k, _)| k == key) {
            lines.push(format!("{key}: {v}"));
        }
    }
    let build = start
        .build
        .as_ref()
        .map_or_else(|_| "unknown".to_string(), |b| b.commit.clone());
    if let Some(t) = output.trace {
        let item = t.finish(&args.out, run, &build, params, args.params.trace)?;
        items.push((session::TRACE_ITEM.into(), item));
    }
    let record = RunRecord {
        run,
        build,
        flags,
        items: items.into_iter().collect(),
    };
    let mut names = name_rows(run, "start", &start);
    names.extend(name_rows(run, "end", &end));
    names.extend(
        output
            .names
            .iter()
            .map(|(k, v)| vec![field(run), field("during"), field(k), field(v)]),
    );
    let n = samples.len();
    let summary = write_run(
        &args.out,
        record,
        samples,
        names,
        format!("{}/{}", tb.numer, tb.denom),
    )?;
    lines.extend(gap_lines(&summary));
    Ok(Report {
        run,
        blocks: output.blocks.len(),
        samples: n,
        lines,
        readback: output.readback,
    })
}

/// Off macOS a run cannot be made: the workloads need Metal.
#[cfg(not(target_os = "macos"))]
pub fn execute(_args: &RunArgs) -> Result<Report, String> {
    Err("spinext-timing run needs macOS and a Metal device".into())
}

/// Off macOS there is no window: the app needs macOS and Metal.
#[cfg(not(target_os = "macos"))]
pub fn execute_app(_args: &AppArgs) -> Result<Report, String> {
    Err("spinext-timing app needs macOS and a Metal device".into())
}

/// The `tile-copy` group's selection (design/020 section 1): its unit is
/// in no default set, is selected by `--blocks tile-copy` only in a build
/// with the feature `app-blocks`, and is refused without it.
#[cfg(test)]
mod tile_copy_tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// The unit's name is `tile-copy`, its constant holds it alone, and
    /// neither the default `--blocks` nor any default set
    /// (`PACED_UNITS` included) names it. Compiled with and without the
    /// feature (design/020 section 8: the test that no default set names
    /// a new unit).
    ///
    /// Catches: `Unit::TileCopy` added to a default set or to the default
    /// selection; a unit named other than the design's.
    #[test]
    fn tile_copy_is_in_no_default_set() {
        assert_eq!(TILE_COPY_UNITS, [Unit::TileCopy]);
        assert_eq!(Unit::TileCopy.name(), "tile-copy");
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        assert!(!d.units.contains(&Unit::TileCopy), "{:?}", d.units);
        let app = parse_app_args(&args(&["--out", "d"])).unwrap();
        assert!(!app.run.units.contains(&Unit::TileCopy));
        for set in [
            &STAGE_UNITS[..],
            &PACED_UNITS[..],
            &B2B_FULL_UNITS[..],
            &PREPARE_UNITS[..],
        ] {
            assert!(!set.contains(&Unit::TileCopy), "{set:?}");
        }
    }

    /// With the feature: `--blocks tile-copy` gives the one unit, for
    /// `run` and `app`; next to another group it keeps the order asked.
    ///
    /// Catches: the arm left out (`no block "tile-copy"`); the unit
    /// refused although the feature is on; a group of several units.
    #[cfg(feature = "app-blocks")]
    #[test]
    fn the_group_selects_its_unit() {
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "tile-copy"])).unwrap();
        assert_eq!(a.units, TILE_COPY_UNITS.to_vec());
        let app = parse_app_args(&args(&["--out", "d", "--blocks", "tile-copy"])).unwrap();
        assert_eq!(app.run.units, TILE_COPY_UNITS.to_vec());
        let both = parse_run_args(&args(&["--out", "d", "--blocks", "flush,tile-copy"])).unwrap();
        assert_eq!(both.units, vec![Unit::Flush, Unit::TileCopy]);
    }

    /// Without the feature: `--blocks tile-copy`, alone or after another
    /// group, is refused for `run` and `app` with an error naming the
    /// feature, as a `baselines` unit is without `baselines`.
    ///
    /// READING: refused at the arguments, as `baselines` is
    /// (`baselines_units`), besides the host's arm (design/020 section 1
    /// cites `workloads/host.rs` 787-790, the host's refusal).
    ///
    /// Catches: the unit selected in a build that cannot run it; an error
    /// that does not say which feature to build with.
    #[cfg(not(feature = "app-blocks"))]
    #[test]
    fn the_group_needs_the_feature() {
        for ask in ["tile-copy", "flush,tile-copy"] {
            let e = parse_run_args(&args(&["--out", "d", "--blocks", ask])).unwrap_err();
            assert!(e.contains("--features app-blocks"), "{ask}: {e:?}");
            let e = parse_app_args(&args(&["--out", "d", "--blocks", ask])).unwrap_err();
            assert!(e.contains("--features app-blocks"), "app {ask}: {e:?}");
        }
    }
}

/// The `text` group's selection (design/020 section 1): its four units are
/// in no default set, are selected by `--blocks text` or by name only in a
/// build with the feature `app-blocks`, and are refused without it.
#[cfg(test)]
mod text_group_tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// The four units are section 1's, in its order and by its names, and
    /// neither the default `--blocks` nor any default set (`PACED_UNITS`
    /// included) names one. Compiled with and without the feature.
    ///
    /// Catches: a `text` unit added to a default set or to the default
    /// selection; a unit left out, or named other than the design's.
    #[test]
    fn text_units_are_in_no_default_set() {
        assert_eq!(
            TEXT_UNITS.map(Unit::name),
            [
                "text:2k-1280x800",
                "text:8k-1920x1080",
                "text:32k-3840x2160",
                "text:8k@28-3840x2160",
            ]
        );
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        let app = parse_app_args(&args(&["--out", "d"])).unwrap();
        for set in [
            &d.units[..],
            &app.run.units[..],
            &STAGE_UNITS[..],
            &PACED_UNITS[..],
            &B2B_FULL_UNITS[..],
            &PREPARE_UNITS[..],
        ] {
            assert!(!set.iter().any(|u| matches!(u, Unit::Text(_))), "{set:?}");
        }
    }

    /// With the feature: `--blocks text` gives the four units in order,
    /// each is also selected by its name, a name of no unit is refused,
    /// and next to another group they keep the order asked.
    ///
    /// Catches: the arm or `unit_by_name`'s entry left out; a `text:`
    /// name that selects the whole group.
    #[cfg(feature = "app-blocks")]
    #[test]
    fn the_text_group_selects_its_units() {
        let units =
            |b: &str| parse_run_args(&args(&["--out", "d", "--blocks", b])).map(|a| a.units);
        assert_eq!(units("text").unwrap(), TEXT_UNITS.to_vec());
        for u in TEXT_UNITS {
            assert_eq!(units(&u.name()).unwrap(), vec![u]);
        }
        assert!(units("text:2k").is_err());
        assert_eq!(
            units("flush,text:8k@28-3840x2160").unwrap(),
            vec![Unit::Flush, TEXT_UNITS[3]]
        );
    }

    /// Without the feature: the group and each unit's name are refused
    /// with an error naming the feature.
    ///
    /// READING: refused at the arguments, as `tile-copy` and `baselines`
    /// are, besides the host's arm.
    ///
    /// Catches: `--blocks text:2k-1280x800` let through where `text` is
    /// refused; an error that does not say which feature to build with.
    #[cfg(not(feature = "app-blocks"))]
    #[test]
    fn the_text_group_needs_the_feature() {
        for ask in ["text", "text:2k-1280x800", "flush,text"] {
            let e = parse_run_args(&args(&["--out", "d", "--blocks", ask])).unwrap_err();
            assert!(e.contains("--features app-blocks"), "{ask}: {e:?}");
        }
    }
}

/// The `text-baselines` group's selection (design/020 section 1): its four
/// units are in no default set, are selected by `--blocks text-baselines`
/// or by name only in a build with both of the features `app-blocks` and
/// `baselines`, and are refused without either.
#[cfg(test)]
mod text_baselines_group_tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// The four units are `text-baselines:` and the `text` units' four
    /// pages, in their order, and neither the default `--blocks` nor any
    /// default set names one. Compiled with and without the features.
    ///
    /// Catches: a unit added to a default set or to the default selection;
    /// a unit left out, named other than the design's, or in another order
    /// than the `text` unit it stands beside.
    #[test]
    fn text_baselines_units_are_in_no_default_set() {
        assert_eq!(
            TEXT_BASELINES_UNITS.map(Unit::name),
            [
                "text-baselines:2k-1280x800",
                "text-baselines:8k-1920x1080",
                "text-baselines:32k-3840x2160",
                "text-baselines:8k@28-3840x2160",
            ]
        );
        assert_eq!(
            TEXT_BASELINES_UNITS.map(|u| u.name().replace("text-baselines:", "text:")),
            TEXT_UNITS.map(Unit::name)
        );
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        let app = parse_app_args(&args(&["--out", "d"])).unwrap();
        for set in [
            &d.units[..],
            &app.run.units[..],
            &STAGE_UNITS[..],
            &PACED_UNITS[..],
            &B2B_FULL_UNITS[..],
            &PREPARE_UNITS[..],
        ] {
            assert!(
                !set.iter().any(|u| matches!(u, Unit::TextBaselines(_))),
                "{set:?}"
            );
        }
    }

    /// With both features: `--blocks text-baselines` gives the four units
    /// in order, each is also selected by its name, `text,text-baselines`
    /// (the comparison of design/020 section 7) gives both groups in that
    /// order, `text` and `baselines` give none of them, and a name of no
    /// unit is refused.
    ///
    /// Catches: the arm or `unit_by_name`'s entry left out; the name taken
    /// by the arm of `text:` or of `baselines`; a unit's name that selects
    /// the whole group.
    #[cfg(all(feature = "app-blocks", feature = "baselines"))]
    #[test]
    fn the_text_baselines_group_selects_its_units() {
        let units =
            |b: &str| parse_run_args(&args(&["--out", "d", "--blocks", b])).map(|a| a.units);
        assert_eq!(
            units("text-baselines").unwrap(),
            TEXT_BASELINES_UNITS.to_vec()
        );
        for u in TEXT_BASELINES_UNITS {
            assert_eq!(units(&u.name()).unwrap(), vec![u]);
        }
        assert_eq!(
            units("text,text-baselines").unwrap(),
            [TEXT_UNITS, TEXT_BASELINES_UNITS].concat()
        );
        assert_eq!(units("text").unwrap(), TEXT_UNITS.to_vec());
        assert_eq!(units("baselines").unwrap(), BASELINES_UNITS.to_vec());
        for no in ["text-baselines:", "text-baselines:2k", "text-baselines:x"] {
            assert!(units(no).is_err(), "{no}");
        }
    }

    /// Without both features (with one of them, or neither): the group and
    /// each unit's name are refused with an error naming both features.
    ///
    /// READING: refused at the arguments, as `text` and `baselines` are,
    /// besides the host's arm.
    ///
    /// Catches: a unit let through with one feature only; an error that
    /// names only one of the features to build with.
    #[cfg(not(all(feature = "app-blocks", feature = "baselines")))]
    #[test]
    fn the_text_baselines_group_needs_both_features() {
        for ask in [
            "text-baselines",
            "text-baselines:2k-1280x800",
            "flush,text-baselines",
        ] {
            let a = args(&["--out", "d", "--blocks", ask]);
            for e in [
                parse_run_args(&a).unwrap_err(),
                parse_app_args(&a).unwrap_err(),
            ] {
                assert!(
                    e.contains("--features baselines,app-blocks"),
                    "{ask}: {e:?}"
                );
            }
        }
    }
}

/// The `first-heavy` group's selection (design/020 section 1): its three
/// units are in no default set, are selected by `--blocks first-heavy` or by
/// name only in a build with the feature `app-blocks`, and are refused
/// without it.
#[cfg(test)]
mod first_heavy_group_tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// The three units are section 1's, in its order and by its names, and
    /// neither the default `--blocks` nor any default set (`PACED_UNITS`
    /// included) names one. Compiled with and without the feature.
    ///
    /// Catches: a unit added to a default set, `PACED_UNITS` first of all;
    /// a unit left out, or named other than the design's.
    #[test]
    fn first_heavy_units_are_in_no_default_set() {
        assert_eq!(
            FIRST_HEAVY_UNITS.map(Unit::name),
            [
                "first-heavy:glyph-1280x800",
                "first-heavy:tiger-2048x2048",
                "first-heavy:paris-move-1280x800",
            ]
        );
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        let app = parse_app_args(&args(&["--out", "d"])).unwrap();
        for set in [
            &d.units[..],
            &app.run.units[..],
            &STAGE_UNITS[..],
            &PACED_UNITS[..],
            &B2B_FULL_UNITS[..],
            &PREPARE_UNITS[..],
        ] {
            assert!(
                !set.iter().any(|u| matches!(u, Unit::FirstHeavy(_))),
                "{set:?}"
            );
        }
    }

    /// With the feature: `--blocks first-heavy` gives the three units in
    /// order, each is also selected by its name, a name of no unit is
    /// refused, `paced` gives none of them, and next to another group they
    /// keep the order asked.
    ///
    /// Catches: the arm or `unit_by_name`'s entry left out; a unit's name
    /// that selects the whole group.
    #[cfg(feature = "app-blocks")]
    #[test]
    fn the_first_heavy_group_selects_its_units() {
        let units =
            |b: &str| parse_run_args(&args(&["--out", "d", "--blocks", b])).map(|a| a.units);
        assert_eq!(units("first-heavy").unwrap(), FIRST_HEAVY_UNITS.to_vec());
        for u in FIRST_HEAVY_UNITS {
            assert_eq!(units(&u.name()).unwrap(), vec![u]);
        }
        for no in [
            "first-heavy:",
            "first-heavy:glyph",
            "first-heavy:paris-1280x800",
        ] {
            assert!(units(no).is_err(), "{no}");
        }
        assert_eq!(units("paced").unwrap(), PACED_UNITS.to_vec());
        assert_eq!(
            units("flush,first-heavy:tiger-2048x2048").unwrap(),
            vec![Unit::Flush, FIRST_HEAVY_UNITS[1]]
        );
    }

    /// Without the feature: the group and each unit's name are refused with
    /// an error naming the feature.
    ///
    /// READING: refused at the arguments, as `text` is, besides the host's
    /// arm.
    ///
    /// Catches: a unit's name let through where the group is refused; an
    /// error that does not say which feature to build with.
    #[cfg(not(feature = "app-blocks"))]
    #[test]
    fn the_first_heavy_group_needs_the_feature() {
        for ask in [
            "first-heavy",
            "first-heavy:glyph-1280x800",
            "flush,first-heavy",
        ] {
            let e = parse_run_args(&args(&["--out", "d", "--blocks", ask])).unwrap_err();
            assert!(e.contains("--features app-blocks"), "{ask}: {e:?}");
        }
    }
}

/// The `game` group's selection (design/020 section 1): its three units are
/// in no default set, are selected by `--blocks game` or by name only in a
/// build with the feature `app-blocks`, and are refused without it.
#[cfg(test)]
mod game_group_tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// The three units are section 1's, in its order and by its names, and
    /// neither the default `--blocks` nor any default set (`PACED_UNITS`
    /// included) names one. Compiled with and without the feature.
    ///
    /// Catches: a unit added to a default set, `PACED_UNITS` first of all;
    /// a unit left out, or named other than the design's.
    #[test]
    fn game_units_are_in_no_default_set() {
        assert_eq!(
            GAME_UNITS.map(Unit::name),
            [
                "game:1920x1080",
                "game:3840x2160",
                "game:hills-1920x1080",
                "game:meadow-1920x1080",
                "game:meadow-3840x2160",
            ]
        );
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        let app = parse_app_args(&args(&["--out", "d"])).unwrap();
        for set in [
            &d.units[..],
            &app.run.units[..],
            &STAGE_UNITS[..],
            &PACED_UNITS[..],
            &B2B_FULL_UNITS[..],
            &PREPARE_UNITS[..],
        ] {
            assert!(!set.iter().any(|u| matches!(u, Unit::Game(_))), "{set:?}");
        }
    }

    /// With the feature: `--blocks game` gives the three units in order, each
    /// is also selected by its name, a name of no unit is refused, `paced`
    /// gives none of them, and next to another group they keep the order
    /// asked.
    ///
    /// Catches: the arm or `unit_by_name`'s entry left out; a unit's name
    /// that selects the whole group.
    #[cfg(feature = "app-blocks")]
    #[test]
    fn the_game_group_selects_its_units() {
        let units =
            |b: &str| parse_run_args(&args(&["--out", "d", "--blocks", b])).map(|a| a.units);
        assert_eq!(units("game").unwrap(), GAME_UNITS.to_vec());
        for u in GAME_UNITS {
            assert_eq!(units(&u.name()).unwrap(), vec![u]);
        }
        for no in ["game:", "game:1920", "game:hills-3840x2160"] {
            assert!(units(no).is_err(), "{no}");
        }
        assert_eq!(units("paced").unwrap(), PACED_UNITS.to_vec());
        assert_eq!(
            units("flush,game:3840x2160").unwrap(),
            vec![Unit::Flush, GAME_UNITS[1]]
        );
    }

    /// Without the feature: the group and each unit's name are refused with
    /// an error naming the feature.
    ///
    /// READING: refused at the arguments, as `text` is, besides the host's
    /// arm.
    ///
    /// Catches: a unit's name let through where the group is refused; an
    /// error that does not say which feature to build with.
    #[cfg(not(feature = "app-blocks"))]
    #[test]
    fn the_game_group_needs_the_feature() {
        for ask in ["game", "game:1920x1080", "flush,game"] {
            let e = parse_run_args(&args(&["--out", "d", "--blocks", ask])).unwrap_err();
            assert!(e.contains("--features app-blocks"), "{ask}: {e:?}");
        }
    }
}

/// The `windows` and `cards` groups' selection: their units are in no default
/// set, are selected by the group or by name only in a build with the feature
/// `app-blocks`, and are refused without it.
#[cfg(test)]
mod windows_and_cards_group_tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// The units' names; the default run is the four default sets' units, in
    /// order, and none of these.
    ///
    /// Catches: a unit added to a default set.
    #[test]
    fn the_units_are_in_no_default_set() {
        assert_eq!(
            WINDOWS_UNITS.map(Unit::name),
            ["windows:1280x800", "windows:3840x2160"]
        );
        assert_eq!(
            CARDS_UNITS.map(Unit::name),
            ["cards:1920x1080", "cards:3840x2160"]
        );
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        let app = parse_app_args(&args(&["--out", "d"])).unwrap();
        let sets = [
            &STAGE_UNITS[..],
            &PACED_UNITS[..],
            &B2B_FULL_UNITS[..],
            &PREPARE_UNITS[..],
        ];
        assert_eq!(d.units, sets.concat());
        assert_eq!(app.run.units, d.units);
        let ours = |u: &Unit| matches!(u, Unit::Windows(_) | Unit::Cards(_));
        assert!(!d.units.iter().any(ours), "{:?}", d.units);
    }

    /// With the feature: each group and each name selects its units, a name
    /// of no unit is refused, and `--bench-markers` needs no `--bench-only`
    /// beside one of them, but does without.
    ///
    /// Catches: the arm or `unit_by_name`'s entry left out; the markers'
    /// check gone for the other groups.
    #[cfg(feature = "app-blocks")]
    #[test]
    fn the_groups_select_their_units() {
        let run = |line: &str| {
            let words: Vec<&str> = line.split(' ').collect();
            parse_run_args(&args(
                &[&["--out", "d", "--blocks"][..], &words[..]].concat(),
            ))
        };
        let units = |line: &str| run(line).map(|a| a.units);
        assert_eq!(units("windows").unwrap(), WINDOWS_UNITS.to_vec());
        assert_eq!(units("cards").unwrap(), CARDS_UNITS.to_vec());
        for u in WINDOWS_UNITS.into_iter().chain(CARDS_UNITS) {
            assert_eq!(units(&u.name()).unwrap(), vec![u]);
        }
        for no in ["windows:", "windows:1920x1080", "cards:1280x800"] {
            assert!(units(no).is_err(), "{no}");
        }
        for ask in ["windows", "cards:3840x2160", "bench,windows"] {
            let r = run(&format!("{ask} --bench-markers")).unwrap();
            assert!(r.params.bench_markers && r.params.bench_only.is_none());
            assert!(!run(ask).unwrap().params.bench_markers);
        }
        let e = run("bench,game --bench-markers").unwrap_err();
        for name in ["--bench-only", "windows", "cards"] {
            assert!(e.contains(name), "{name}: {e}");
        }
    }

    /// `bench_markers` without `bench_only`, as a run of `windows` or
    /// `cards` beside `bench` has it, leaves `bench`'s blocks as they are.
    ///
    /// Catches: `bench` running one block alone, or in another order.
    #[test]
    fn the_markers_alone_leave_bench_as_it_is() {
        let plain = Params::default();
        let markers = Params {
            bench_markers: true,
            ..plain
        };
        let variants = workloads::bench::bench_variants;
        assert_eq!(variants(&markers), [true, false]);
        assert_eq!(variants(&markers), variants(&plain));
    }

    /// Without the feature: the groups and each unit's name are refused with
    /// an error naming the feature.
    ///
    /// Catches: a unit's name let through where the group is refused.
    #[cfg(not(feature = "app-blocks"))]
    #[test]
    fn the_groups_need_the_feature() {
        for ask in [
            "windows",
            "windows:1280x800",
            "flush,cards",
            "cards:3840x2160",
        ] {
            let e = parse_run_args(&args(&["--out", "d", "--blocks", ask])).unwrap_err();
            assert!(e.contains("--features app-blocks"), "{ask}: {e:?}");
        }
    }
}

/// `Params::rotation` (design/020 sections 1 and 7): the runs already in
/// the output directory, given to the units and kept out of the run's
/// `params` item.
#[cfg(test)]
mod rotation_tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// The Steps row's third test: `rotation` is absent from the
    /// `params` item. The default parameters' item is today's string,
    /// whatever the rotation (0, 1, 7), and with `busy_loop` and
    /// `bench_only` set it still names no rotation.
    ///
    /// Catches: `rotation N` appended to the item (every existing
    /// table's header would change between runs of one comparison).
    #[test]
    fn rotation_is_absent_from_the_params_item() {
        let today = "size 1280x800 tile 16 period_ns 8333333 samples 31 paced_frames 241 warmup \
                     120 probe_every 30 probe_factor 1";
        for rotation in [0, 1, 7] {
            let p = Params {
                rotation,
                ..Params::default()
            };
            assert_eq!(params_item(&p), today, "rotation {rotation}");
            let q = Params {
                rotation,
                busy_fraction: 0.25,
                bench_only: Some(workloads::bench::BenchKind::parse("move").unwrap()),
                ..Params::default()
            };
            let item = params_item(&q);
            assert_eq!(
                item,
                format!("{today} busy_loop 0.25 bench_only move"),
                "rotation {rotation}"
            );
            assert!(!item.contains("rotation"), "{item}");
        }
    }

    /// `rotation` is 0 by default and in every parsed `run` and `app`;
    /// no argument sets it.
    ///
    /// Catches: a default other than 0 (the new groups' first run
    /// reversed); a flag that sets it apart from the output directory.
    #[test]
    fn rotation_defaults_to_0() {
        assert_eq!(Params::default().rotation, 0);
        let r = parse_run_args(&args(&["--out", "d", "--samples", "3"])).unwrap();
        assert_eq!(r.params.rotation, 0);
        let a = parse_app_args(&args(&["--out", "d"])).unwrap();
        assert_eq!(a.run.params.rotation, 0);
        assert!(parse_run_args(&args(&["--out", "d", "--rotation", "1"])).is_err());
    }

    /// A run's units get `rotation` = the runs already in `runs.tsv`
    /// (the value `rotated` takes), every other parameter unchanged.
    ///
    /// Catches: `rotation` left at 0 (every run's blocks in one order,
    /// the bias section 7 removes kept); the run's own number (one
    /// more) given; another field changed with it.
    #[test]
    fn a_run_takes_the_earlier_runs_as_rotation() {
        let p = Params {
            width: 640,
            b2b_samples: 3,
            busy_fraction: 0.1,
            ..Params::default()
        };
        for earlier in [0, 1, 2, 15] {
            let got = run_params(&p, earlier);
            assert_eq!(got.rotation, earlier);
            assert_eq!(
                Params {
                    rotation: p.rotation,
                    ..got
                },
                p
            );
        }
    }
}
