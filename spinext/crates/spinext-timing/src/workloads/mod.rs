// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The workloads the harness times (design/009, "Structure"), and the
//! pure functions that turn what they observed into TSV rows.
//!
//! A workload sees its host only through the frame-start callback the
//! host gives it: a loop (b2b), a sleep to a period (paced), or in the
//! window the display link's update (display-paced, [`display`]). On macOS
//! the workloads are `metal`'s stage set (the blocks of
//! `spinext-metal/examples/stage_timing.rs`), `metal`'s paced full
//! redraw with paths retained, rendered in place, and the same frame
//! rendered back to back (the back-to-back whole-frame blocks, D-44),
//! `spinext_core::prepare` over every fill of a scene back to back
//! (the `prepare` blocks, CPU only), and retained renders whose damage is
//! the timing programs' 640 × 400 rectangle or a step of S2's typing
//! recording (the `damage` and `typing` blocks, design/010 step sp1),
//! and scripted views of the bench scenes through the demo's frame
//! builder (the `bench` blocks, design/013 step dm4, [`mod@bench`]),
//! and churn frames, one fill rasterized and the previous frame's
//! released while that frame may still run (the `churn` blocks,
//! design/014 step tl0), and the second preparation's `flatten`,
//! `place` and `prepare-alt` blocks (design/016, CPU only), and whole
//! frames on `cpu` and `simd` with the fills prepared by `place` and
//! `transform_flat` or by `prepare` (the `frame-flat` and
//! `frame-prepare` blocks, design/016, CPU only), and `flatten`, `place`
//! and `prepare-alt` on the fills of the demo's zoom frames of the bench
//! scenes (D-81, CPU only), and the `bench` blocks at tile sizes 16, 8
//! and 4 (the `bench-tiles` blocks, OQ-41), and whole frames on `metal`
//! with the fills prepared by `place` and `transform_flat` or by
//! `prepare` (the `frame-flat-metal` and `frame-prepare-metal` blocks,
//! D-83 item 2), and the `frame-flat-metal` frames of Tiger and Paris
//! with the piece capacity forced to one more chain (the
//! `frame-chains-base` and `frame-chains-plus1` blocks, design/017's
//! experiment before the build, item 3), and the `bench` blocks' views
//! and a level crossing drawn under the second preparation (the
//! `bench-second` blocks, design/017 step g7), and the `bench-second`
//! zoom frame of Tiger at 2048 × 2048 with its flush joined to the render
//! and apart from it, and the `bench` and `bench-second` zoom frame of
//! Paris at 1280 × 800 paced at 100 ms (the `flush-apart` and
//! `bench-paced` blocks, design/019 section 8), the `bench` move frame of
//! Paris under one instance that covers the surface, a fill or an image
//! (the `image-cover` blocks, design/024 prediction 9), level crossings of
//! Tiger and Paris with the paths without curves held once for all levels
//! or not (the `shared-levels` blocks, design/027 section 5,
//! [`shared_levels`]), and the test kit's desktop with eight windows and the
//! demo's cards with shadows and a blur (the `windows` and `cards` blocks);
//! [`run_units`] runs them.
//! design/017's counts, CPU only, are the subcommand [`flat_counts`]
//! (macOS), its bounds and R in [`flat_bounds`].
//! The types and functions here that hold no GPU state are plain Rust on
//! every host.
//!
//! Each block yields [`FrameObs`], one per timed frame or stage sample,
//! and [`ProbeObs`], one per calibration probe. [`frame_records`] and
//! [`probe_records`] turn them into `samples.tsv` rows, [`summarize`]
//! turns those into `summary.tsv` rows, [`gpu_within_wall`] checks a row's
//! GPU times against its wall span.

use std::collections::BTreeMap;

use crate::profile::{CoreMap, CoreType, ProcessCpuTime, Timebase};
use crate::stats::{SlowThresholds, pooled_median, quartiles, run_medians, slow_share};
use crate::trace::{TRACE_EVENTS, TraceMode};
use crate::tsv::{SampleRecord, SummaryRecord};

#[cfg(all(target_os = "macos", feature = "app-blocks"))]
pub mod app_counts;
#[cfg(all(target_os = "macos", feature = "app-blocks"))]
pub mod app_text;
#[cfg(all(target_os = "macos", feature = "app-blocks", feature = "baselines"))]
pub mod app_text_baselines;
#[cfg(all(target_os = "macos", feature = "baselines"))]
pub mod baselines;
pub mod bench;
#[cfg(target_os = "macos")]
mod bench_blocks;
#[cfg(target_os = "macos")]
mod bench_second;
pub mod busy;
#[cfg(all(target_os = "macos", feature = "app-blocks"))]
mod cards;
#[cfg(target_os = "macos")]
mod churn;
#[cfg(target_os = "macos")]
pub mod crossing;
#[cfg(target_os = "macos")]
mod damage;
pub mod display;
#[cfg(all(target_os = "macos", feature = "app-blocks"))]
pub mod first_heavy;
#[cfg(target_os = "macos")]
mod flat;
#[cfg(target_os = "macos")]
mod flat_bench;
pub mod flat_bounds;
#[cfg(target_os = "macos")]
mod flat_frame;
#[cfg(target_os = "macos")]
mod flat_metal;
#[cfg(target_os = "macos")]
mod flush_overlap;
#[cfg(all(target_os = "macos", feature = "app-blocks"))]
pub mod game;
#[cfg(target_os = "macos")]
pub mod gpu_probe;
pub mod grid;
#[cfg(target_os = "macos")]
mod host;
#[cfg(target_os = "macos")]
mod image_cover;
#[cfg(target_os = "macos")]
mod paced;
#[cfg(target_os = "macos")]
mod prepare;
pub mod shared_levels;
#[cfg(target_os = "macos")]
mod stages;
#[cfg(all(test, target_os = "macos"))]
mod trace_buffers;
#[cfg(all(test, target_os = "macos"))]
mod trace_clock;
#[cfg(all(test, target_os = "macos"))]
mod trace_glyph;
#[cfg(all(test, target_os = "macos"))]
mod trace_gpu;
#[cfg(all(target_os = "macos", feature = "app-blocks"))]
mod windows;
#[cfg(target_os = "macos")]
mod xform;

#[cfg(target_os = "macos")]
pub use damage::{damage_rects_text, typing_steps};
#[cfg(target_os = "macos")]
pub(crate) use host::run_units_in;
#[cfg(target_os = "macos")]
pub use host::{RunOutput, run_units};

/// The thread profile of a run (design/009, "The experiment").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// User-interactive quality of service only.
    V1,
    /// V1, the process activity `NSActivityUserInteractive`, the
    /// time-constraint policy at the block's period (b2b blocks: the
    /// display's), and on paced blocks a workgroup interval started and
    /// finished around each frame with the frame's deadline.
    V2,
}

impl Profile {
    /// `v1` or `v2`.
    pub fn name(self) -> &'static str {
        match self {
            Profile::V1 => "v1",
            Profile::V2 => "v2",
        }
    }

    /// The profile `v1` or `v2` names.
    pub fn parse(s: &str) -> Option<Profile> {
        match s {
            "v1" => Some(Profile::V1),
            "v2" => Some(Profile::V2),
            _ => None,
        }
    }
}

/// A unit of a run: a group of blocks that share setup, run in an order
/// rotated from run to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// The stage set's `flush` blocks: Glyph's, Glyph rounded's and the
    /// three worst-case segments' rasterize chains, and the compaction.
    Flush,
    /// The stage set's `render` and `composite` blocks of a scene
    /// (`glyph` or `glyph-rounded`).
    Render(&'static str),
    /// The stage set's `paced` blocks: Glyph's retained whole-surface
    /// render, in-place render and copy, at 16.7 ms.
    StagePaced,
    /// `metal`'s paced full redraw of a scene (`glyph`, `line`,
    /// `paragraph`).
    Paced(&'static str),
    /// The same frame as [`Unit::Paced`]'s, rendered back to back: the
    /// back-to-back whole-frame block of a scene, [`B2B_FULL_FRAMES`]
    /// timed frames.
    B2bFull(&'static str),
    /// `spinext_core::prepare` over every fill of a scene (`glyph`,
    /// `line`, `paragraph`), back to back, CPU only: [`PREPARE_FRAMES`]
    /// timed frames. Two blocks ([`prepare_blocks`]): the one-shot
    /// function's, then the same frames with one `spinext_core::Preparer`
    /// held for the block and used for every fill of every frame
    /// (design/011, "Measurement plan").
    Prepare(&'static str),
    /// Retained renders of a multi-app scene (`glyph`, `line`,
    /// `paragraph`, each also `-rounded`) whose damage is the 640 × 400
    /// rectangle ([`window_damage`]), back to back: a sampled block and
    /// one without markers.
    Damage(&'static str),
    /// Retained renders of steps [`TYPING_STEPS`] of S2's typing
    /// recording at a granularity (`glyph`, `line`, `paragraph`), each
    /// with the step's own damage, back to back: per step a sampled block
    /// and one without markers.
    Typing(&'static str),
    /// Scripted views of a bench scene at a surface size
    /// (`tiger-1280x800`, ..., [`bench::BENCH_UNITS`]) through the demo's
    /// frame builder, back to back: per frame kind a sampled block and one
    /// without markers. The unit's own size, not the parameters'.
    Bench(&'static str),
    /// Churn frames of a multi-app scene (`glyph`, `line`) over the
    /// 640 × 400 rectangle, `metal` in place, back to back: each frame
    /// rasterizes one fill again under a new id, renders naming it,
    /// releases the id the previous frame named, then waits for the
    /// previous frame (design/014, "What to measure, and when").
    /// [`CHURN_FRAMES`] timed frames.
    Churn(&'static str),
    /// Experiment x12b (design/012, "The experiment before the build",
    /// part (b)): the second preparation's integer transform kernel and a
    /// float kernel over this many seeded points, alternating command
    /// buffers, back to back. [`XFORM_FRAMES`] timed samples.
    Xform(u32),
    /// The second preparation's flattening (design/016, "What to
    /// measure"): `spinext_core::flatten` over every fill of a scene
    /// (`glyph`, `line`, `paragraph`) at its level, back to back, CPU
    /// only: [`FLAT_FRAMES`] timed frames, one block ([`flatten_block`]).
    /// With a bench unit's name (`tiger-1280x800`, ...,
    /// [`FLAT_BENCH_UNITS`]), the fills of the demo's zoom frame instead
    /// (D-81): one block ([`flatten_bench_block`]).
    Flatten(&'static str),
    /// The second preparation's transform change: every fill of a scene
    /// flattened at setup, each frame `spinext_core::place` and
    /// `spinext_core::transform_flat` for every fill, at scales 1.0 and
    /// 1.1 alternating from frame to frame, back to back, CPU only:
    /// [`FLAT_FRAMES`] timed frames, one block ([`place_block`]). With a
    /// bench unit's name, the demo's zoom views A and B alternating
    /// (D-81): one block ([`place_bench_block`]).
    Place(&'static str),
    /// The baseline of [`Unit::Place`]: the same alternating frames
    /// with every fill prepared by `spinext_core::prepare`: [`FLAT_FRAMES`]
    /// timed frames, one block ([`prepare_alt_block`]). With a bench
    /// unit's name, one block ([`prepare_alt_bench_block`]).
    PrepareAlt(&'static str),
    /// Whole frames with the second preparation (design/016, "What to
    /// measure"): each frame every fill of a scene (`glyph`, `line`,
    /// `paragraph`) placed by `spinext_core::place` and
    /// `spinext_core::transform_flat` from paths flattened at setup, at
    /// scales 1.0 and 1.1 alternating, then rasterized, the whole surface
    /// rendered and the rasters released, back to back, CPU only. Three
    /// blocks ([`frame_flat_blocks`]): `cpu` ([`FRAME_CPU_FRAMES`] timed
    /// frames), `simd` at 1 thread and at its default thread count
    /// ([`FLAT_FRAMES`] each).
    FrameFlat(&'static str),
    /// The baseline of [`Unit::FrameFlat`]: the same frames with every
    /// fill prepared by `spinext_core::prepare`; three blocks
    /// ([`frame_prepare_blocks`]) with the same frame counts.
    FramePrepare(&'static str),
    /// [`Unit::Bench`]'s blocks without markers of the kinds
    /// [`bench::tile_kinds_of`] gives, each at every tile size of
    /// [`bench::TILE_SIZES`] (OQ-41, D-83 item 2).
    BenchTiles(&'static str),
    /// Whole frames on `metal` in place with the second preparation
    /// (D-83 item 2): the fills of [`Unit::FrameFlat`] (`glyph`, `line`,
    /// `paragraph`) or of [`Unit::Place`]'s bench units
    /// (`tiger-1280x800`, `paris-1280x800`, and in `flat-frame-gpu`
    /// `tiger-2048x2048`, `paris-2048x2048`), placed by
    /// `spinext_core::place` and `spinext_core::transform_flat`, then
    /// rasterized, the whole surface rendered in place and waited for, and
    /// the rasters released, back to back. One block
    /// ([`frame_metal_block`]).
    FrameFlatMetal(&'static str),
    /// The baseline of [`Unit::FrameFlatMetal`]: the same frames with
    /// every fill prepared by `spinext_core::prepare`. One block.
    FramePrepareMetal(&'static str),
    /// [`Unit::FrameFlatMetal`]'s frames of a bench scene
    /// (`tiger-1280x800`, `paris-1280x800`), the baseline of
    /// [`Unit::FrameChainsPlus`] in the same run (design/017's experiment
    /// before the build, item 3). One block ([`frame_chains_block`]).
    FrameChainsBase(&'static str),
    /// [`Unit::FrameChainsBase`]'s frames with the renderer's piece
    /// capacity forced lower (`force_piece_capacity`) so that each view's
    /// flush cuts exactly one more chain, no fill chunked. One block.
    FrameChainsPlus(&'static str),
    /// [`Unit::FrameFlatMetal`]'s frames drawn through design/017's
    /// `FlatRenderer` on `metal`: every path flattened and uploaded once at
    /// setup, each frame `place_figures` for every fill, then
    /// `rasterize_placed_all`, the whole surface rendered in place and
    /// waited for, and the rasters released, back to back. One block
    /// ([`frame_gpuflat_block`]).
    FrameGpuFlatMetal(&'static str),
    /// [`Unit::Bench`]'s views without markers drawn under the second
    /// preparation (design/017, "The `bench-second` blocks"): every kind
    /// of [`bench::kinds_of`] and the level crossing. One block each.
    BenchSecond(&'static str),
    /// [`Unit::Bench`]'s zoom views drawn by the Vello renderers (the
    /// `baselines` blocks, design/009 goal 6, D-90): with the feature
    /// `baselines` only, else the run is refused
    /// ([`BASELINES_NEEDS_FEATURE`]).
    Baselines(&'static str),
    /// T tiles of a seeded order copied between two 1280 × 800 targets on
    /// the CPU, for each T of 8, 64, 512 and 4,000 (the `tile-copy` group,
    /// design/020 sections 1 and 2): with the feature `app-blocks` only,
    /// else the run is refused.
    TileCopy,
    /// Frames of a page of body text on `metal` in place and `simd`, back
    /// to back (the `text` group, design/020 sections 1 and 3): the page
    /// and surface its name gives (`2k-1280x800`: 2,000 glyphs at 14 px;
    /// `8k@28-3840x2160`: 8,000 at 28 px). Its own surface size, not the
    /// parameters'. With the feature `app-blocks` only, else the run is
    /// refused.
    Text(&'static str),
    /// The pages of [`Unit::Text`] drawn by Vello's renderers from their
    /// glyph runs, back to back (the `text-baselines` group, design/020
    /// sections 1 and 4): the page and surface its name gives, as
    /// [`Unit::Text`]'s. With the features `app-blocks` and `baselines`
    /// only, else the run is refused.
    TextBaselines(&'static str),
    /// A heavy frame after a run of light ones, `metal` in place (the
    /// `first-heavy` group, design/020 sections 1 and 5): the heavy frame
    /// back to back, and paced in cycles after 1, 10 and 30 light ones. The
    /// scene and the surface size its name gives, not the parameters'. With
    /// the feature `app-blocks` only, else the run is refused.
    FirstHeavy(&'static str),
    /// A side-scrolling scene, `metal` in place, driven on `FlatRenderer`
    /// (the `game` group, design/020 sections 1 and 6): five layers that
    /// scroll at fractions of the camera's speed, 500 shared instances and
    /// eight turning characters, a block a layer policy. The surface size
    /// its name gives, not the parameters'; `hills-` before it draws five
    /// opaque hills for the layers, and `meadow-` is the drawn side scroller
    /// with its own blocks. With the feature `app-blocks` only, else the run
    /// is refused.
    Game(&'static str),
    /// The test kit's desktop with eight windows, glyph by glyph, `metal` in
    /// place (the `windows` group): one window moved by whole pixels, and
    /// one page scrolled, each back to back and paced at 60 Hz. The surface
    /// size its name gives, not the parameters'. With the feature
    /// `app-blocks` only, else the run is refused.
    Windows(&'static str),
    /// The demo's cards with soft shadows, one of them moving, `metal` in
    /// place (the `cards` group): alone, with the panel drawn from its kept
    /// blur, and with the blur made again each frame, each back to back and
    /// paced at 60 Hz. The surface size its name gives, not the parameters'.
    /// With the feature `app-blocks` only, else the run is refused.
    Cards(&'static str),
    /// design/019 section 8 (step f0): `bench-second`'s zoom frame of a
    /// bench unit (`tiger-2048x2048`), no markers, in two blocks: the
    /// flush joined to the render (`joined`), and the flush apart
    /// (`apart`: `Hooks::flush_no_wait()` between the build and
    /// `render_in_place`). [`FLUSH_APART_UNITS`]; the group
    /// `flush-apart`.
    FlushApart(&'static str),
    /// design/019 section 8 (step f0): `timed_frame`'s zoom frame of a
    /// bench unit (`paris-1280x800`), no markers, paced at 100 ms, in two
    /// blocks: `bench`'s builder and `bench-second`'s (`second`).
    /// [`BENCH_PACED_UNITS`]; the group `bench-paced`.
    BenchPaced(&'static str),
    /// design/024 prediction 9: `bench`'s move frame of a bench unit
    /// (`paris-1280x800`, `paris-2048x2048`), with stage markers, under one
    /// last instance that covers the surface ([`Params::cover`]): one block
    /// ([`bench::image_cover_block`]), whose name does not say which cover.
    /// [`IMAGE_COVER_UNITS`]; the group `image-cover`.
    ImageCover(&'static str),
    /// design/027 section 5 (step s2): level crossings of a bench unit
    /// and its zoom frame, every stage's shared levels at
    /// [`shared_levels::SHARED_LEVELS_CAP`], one block for each of
    /// [`shared_levels::SharedKind::ALL`]. [`SHARED_LEVELS_UNITS`]; the
    /// group `shared-levels`.
    SharedLevels(&'static str),
}

impl Unit {
    /// The unit's name: `flush`, `render:glyph`, `stage-paced`,
    /// `paced:line`, `b2b:line`, `prepare:line`, `damage:line-rounded`,
    /// `typing:line`, `bench:paris-1280x800`, `churn:glyph`,
    /// `flatten:line`, `place:line`, `prepare-alt:line`,
    /// `frame-flat:line`, `frame-prepare:line`, `bench-tiles:tiger-1280x800`,
    /// `frame-flat-metal:line`, `frame-prepare-metal:line`,
    /// `frame-chains-base:paris-1280x800`,
    /// `frame-chains-plus1:paris-1280x800`,
    /// `frame-gpuflat-metal:paris-2048x2048`, ...
    pub fn name(self) -> String {
        match self {
            Unit::Flush => "flush".into(),
            Unit::Render(s) => format!("render:{s}"),
            Unit::StagePaced => "stage-paced".into(),
            Unit::Paced(s) => format!("paced:{s}"),
            Unit::B2bFull(s) => format!("b2b:{s}"),
            Unit::Prepare(s) => format!("prepare:{s}"),
            Unit::Damage(s) => format!("damage:{s}"),
            Unit::Typing(s) => format!("typing:{s}"),
            Unit::Bench(s) => format!("bench:{s}"),
            Unit::Churn(s) => format!("churn:{s}"),
            Unit::Xform(n) => format!("xform:{n}"),
            Unit::Flatten(s) => format!("flatten:{s}"),
            Unit::Place(s) => format!("place:{s}"),
            Unit::PrepareAlt(s) => format!("prepare-alt:{s}"),
            Unit::FrameFlat(s) => format!("frame-flat:{s}"),
            Unit::FramePrepare(s) => format!("frame-prepare:{s}"),
            Unit::BenchTiles(s) => format!("bench-tiles:{s}"),
            Unit::FrameFlatMetal(s) => format!("frame-flat-metal:{s}"),
            Unit::FramePrepareMetal(s) => format!("frame-prepare-metal:{s}"),
            Unit::FrameChainsBase(s) => format!("frame-chains-base:{s}"),
            Unit::FrameChainsPlus(s) => format!("frame-chains-plus1:{s}"),
            Unit::FrameGpuFlatMetal(s) => format!("frame-gpuflat-metal:{s}"),
            Unit::BenchSecond(s) => format!("bench-second:{s}"),
            Unit::Baselines(s) => format!("baselines:{s}"),
            Unit::TileCopy => "tile-copy".into(),
            Unit::Text(s) => format!("text:{s}"),
            Unit::TextBaselines(s) => format!("text-baselines:{s}"),
            Unit::FirstHeavy(s) => format!("first-heavy:{s}"),
            Unit::Game(s) => format!("game:{s}"),
            Unit::Windows(s) => format!("windows:{s}"),
            Unit::Cards(s) => format!("cards:{s}"),
            Unit::FlushApart(s) => format!("flush-apart:{s}"),
            Unit::BenchPaced(s) => format!("bench-paced:{s}"),
            Unit::ImageCover(s) => format!("image-cover:{s}"),
            Unit::SharedLevels(s) => format!("shared-levels:{s}"),
        }
    }

    /// Whether the unit's blocks obey [`Params::image_form`]: the stage
    /// set's (`flush` draws no frame) and `bench`'s.
    ///
    /// ```
    /// use spinext_timing::workloads::Unit;
    /// assert!(Unit::Bench("paris-1280x800").takes_image_form());
    /// assert!(!Unit::Damage("glyph").takes_image_form());
    /// ```
    pub fn takes_image_form(self) -> bool {
        matches!(
            self,
            Unit::Flush | Unit::Render(_) | Unit::StagePaced | Unit::Bench(_)
        )
    }
}

/// The `baselines` units, over [`bench::BENCH_UNITS`]' four units
/// (`baselines:tiger-1280x800`, ...). Not in the default set; run only in
/// a build with the feature `baselines`.
pub const BASELINES_UNITS: [Unit; 4] = [
    Unit::Baselines("tiger-1280x800"),
    Unit::Baselines("tiger-2048x2048"),
    Unit::Baselines("paris-1280x800"),
    Unit::Baselines("paris-2048x2048"),
];

/// The error for the `baselines` group, or one of its units, in a build
/// without the feature `baselines`.
pub const BASELINES_NEEDS_FEATURE: &str =
    "the baselines blocks need spinext-timing built with --features baselines";

/// The `tile-copy` units (design/020 section 1): the one unit
/// `tile-copy`. Not in the default set; run only in a build with the
/// feature `app-blocks`.
pub const TILE_COPY_UNITS: [Unit; 1] = [Unit::TileCopy];

/// Why a `tile-copy` unit is refused in a build without the feature
/// `app-blocks`.
pub const TILE_COPY_NEEDS_FEATURE: &str =
    "the tile-copy blocks need spinext-timing built with --features app-blocks";

/// The `text` units (design/020 section 1). Not in the default set; run
/// only in a build with the feature `app-blocks`.
pub const TEXT_UNITS: [Unit; 4] = [
    Unit::Text("2k-1280x800"),
    Unit::Text("8k-1920x1080"),
    Unit::Text("32k-3840x2160"),
    Unit::Text("8k@28-3840x2160"),
];

/// Why a `text` unit is refused in a build without the feature
/// `app-blocks`.
pub const TEXT_NEEDS_FEATURE: &str =
    "the text blocks need spinext-timing built with --features app-blocks";

/// The `text-baselines` units (design/020 section 1), over [`TEXT_UNITS`]'
/// four pages. Not in the default set; run only in a build with the
/// features `app-blocks` and `baselines`.
pub const TEXT_BASELINES_UNITS: [Unit; 4] = [
    Unit::TextBaselines("2k-1280x800"),
    Unit::TextBaselines("8k-1920x1080"),
    Unit::TextBaselines("32k-3840x2160"),
    Unit::TextBaselines("8k@28-3840x2160"),
];

/// Why a `text-baselines` unit is refused in a build without both of the
/// features `app-blocks` and `baselines`.
pub const TEXT_BASELINES_NEEDS_FEATURES: &str =
    "the text-baselines blocks need spinext-timing built with --features baselines,app-blocks";

/// The `first-heavy` units (design/020 section 1). Not in the default set,
/// not in [`PACED_UNITS`]; run only in a build with the feature
/// `app-blocks`.
pub const FIRST_HEAVY_UNITS: [Unit; 3] = [
    Unit::FirstHeavy("glyph-1280x800"),
    Unit::FirstHeavy("tiger-2048x2048"),
    Unit::FirstHeavy("paris-move-1280x800"),
];

/// Why a `first-heavy` unit is refused in a build without the feature
/// `app-blocks`.
pub const FIRST_HEAVY_NEEDS_FEATURE: &str =
    "the first-heavy blocks need spinext-timing built with --features app-blocks";

/// The `game` units (design/020 section 1). Not in the default set, not in
/// [`PACED_UNITS`]; run only in a build with the feature `app-blocks`.
///
/// The units `meadow-...` are the drawn side scroller (`game::meadow`), not
/// a scene of the design's.
pub const GAME_UNITS: [Unit; 5] = [
    Unit::Game("1920x1080"),
    Unit::Game("3840x2160"),
    Unit::Game("hills-1920x1080"),
    Unit::Game("meadow-1920x1080"),
    Unit::Game("meadow-3840x2160"),
];

/// Why a `game` unit is refused in a build without the feature
/// `app-blocks`.
pub const GAME_NEEDS_FEATURE: &str =
    "the game blocks need spinext-timing built with --features app-blocks";

/// The `windows` units. Not in the default set, not in [`PACED_UNITS`]; run
/// only in a build with the feature `app-blocks`.
pub const WINDOWS_UNITS: [Unit; 2] = [Unit::Windows("1280x800"), Unit::Windows("3840x2160")];

/// Why a `windows` unit is refused in a build without the feature
/// `app-blocks`.
pub const WINDOWS_NEEDS_FEATURE: &str =
    "the windows blocks need spinext-timing built with --features app-blocks";

/// The `cards` units. Not in the default set, not in [`PACED_UNITS`]; run
/// only in a build with the feature `app-blocks`.
pub const CARDS_UNITS: [Unit; 2] = [Unit::Cards("1920x1080"), Unit::Cards("3840x2160")];

/// Why a `cards` unit is refused in a build without the feature
/// `app-blocks`.
pub const CARDS_NEEDS_FEATURE: &str =
    "the cards blocks need spinext-timing built with --features app-blocks";

/// design/019 section 8: the `flush-apart` unit, Tiger at
/// 2048 × 2048. Not in the default set.
pub const FLUSH_APART_UNITS: [Unit; 1] = [Unit::FlushApart("tiger-2048x2048")];

/// design/019 section 8: the `bench-paced` unit, Paris at 1280 × 800.
/// Not in the default set, not in [`PACED_UNITS`].
pub const BENCH_PACED_UNITS: [Unit; 1] = [Unit::BenchPaced("paris-1280x800")];

/// The `image-cover` units (design/024 prediction 9): Paris at both sizes.
/// Not in the default set.
pub const IMAGE_COVER_UNITS: [Unit; 2] = [
    Unit::ImageCover("paris-1280x800"),
    Unit::ImageCover("paris-2048x2048"),
];

/// design/027 section 5: the `shared-levels` units, Tiger and Paris at
/// 1280 × 800. Not in the default set.
pub const SHARED_LEVELS_UNITS: [Unit; 2] = [
    Unit::SharedLevels("tiger-1280x800"),
    Unit::SharedLevels("paris-1280x800"),
];

/// The `bench-second` units, over [`bench::BENCH_UNITS`]' four units
/// (`bench-second:tiger-1280x800`, ...). Not in the default set.
pub const BENCH_SECOND_UNITS: [Unit; 4] = [
    Unit::BenchSecond("tiger-1280x800"),
    Unit::BenchSecond("tiger-2048x2048"),
    Unit::BenchSecond("paris-1280x800"),
    Unit::BenchSecond("paris-2048x2048"),
];

/// The stage set's units, in `stage_timing.rs`'s order.
pub const STAGE_UNITS: [Unit; 4] = [
    Unit::Flush,
    Unit::Render("glyph"),
    Unit::Render("glyph-rounded"),
    Unit::StagePaced,
];

/// The paced full redraw's units.
pub const PACED_UNITS: [Unit; 3] = [
    Unit::Paced("glyph"),
    Unit::Paced("line"),
    Unit::Paced("paragraph"),
];

/// The back-to-back whole-frame units: the paced full redraw's frames
/// with no pause between them (D-44).
pub const B2B_FULL_UNITS: [Unit; 3] = [
    Unit::B2bFull("glyph"),
    Unit::B2bFull("line"),
    Unit::B2bFull("paragraph"),
];

/// The `prepare` units: every fill of a scene prepared, back to back.
pub const PREPARE_UNITS: [Unit; 3] = [
    Unit::Prepare("glyph"),
    Unit::Prepare("line"),
    Unit::Prepare("paragraph"),
];

/// The `damage` units (design/010, sp1): each multi-app scene, plain and
/// rounded, rendered retained over the 640 × 400 rectangle. Not in the
/// default set.
pub const DAMAGE_UNITS: [Unit; 6] = [
    Unit::Damage("glyph"),
    Unit::Damage("glyph-rounded"),
    Unit::Damage("line"),
    Unit::Damage("line-rounded"),
    Unit::Damage("paragraph"),
    Unit::Damage("paragraph-rounded"),
];

/// The `typing` units (design/010, sp1): S2's typing recording at each
/// granularity, steps [`TYPING_STEPS`]. Plain windows only: S2 recorded
/// no rounded variant, and `s4-timing.md` item 1 timed none. Not in the
/// default set.
pub const TYPING_UNITS: [Unit; 3] = [
    Unit::Typing("glyph"),
    Unit::Typing("line"),
    Unit::Typing("paragraph"),
];

/// The `churn` units (design/014, step tl0): Glyph's and Line's churn
/// frames. Not in the default set.
pub const CHURN_UNITS: [Unit; 2] = [Unit::Churn("glyph"), Unit::Churn("line")];

/// Timed frames of a `churn` block, as many as a back-to-back
/// whole-frame block's.
pub const CHURN_FRAMES: usize = B2B_FULL_FRAMES;

/// The `xform` units (experiment x12b): the transform kernels at Line's
/// point count, 73,709, and ten times it. Not in the default set.
pub const XFORM_UNITS: [Unit; 2] = [Unit::Xform(73_709), Unit::Xform(737_090)];

/// Timed samples of an `xform` block, as many as a back-to-back
/// whole-frame block's; each sample is one command buffer of each kernel.
pub const XFORM_FRAMES: usize = B2B_FULL_FRAMES;

/// The second preparation's units (design/016, step p3-4): `flatten`,
/// `place` and `prepare-alt` of Glyph, Line and Paragraph, in that
/// order. Not in the default set.
pub const FLAT_UNITS: [Unit; 9] = [
    Unit::Flatten("glyph"),
    Unit::Flatten("line"),
    Unit::Flatten("paragraph"),
    Unit::Place("glyph"),
    Unit::Place("line"),
    Unit::Place("paragraph"),
    Unit::PrepareAlt("glyph"),
    Unit::PrepareAlt("line"),
    Unit::PrepareAlt("paragraph"),
];

/// Timed frames of a `flatten`, `place` or `prepare-alt` block, as many
/// as a back-to-back whole-frame block's.
pub const FLAT_FRAMES: usize = B2B_FULL_FRAMES;

/// The second preparation on the demo's scenes (D-81, step p3-6):
/// `flatten`, `place` and `prepare-alt` of Tiger and Paris-30k at
/// 1280 × 800 and 2048 × 2048, in that order, on the fills of the
/// demo's zoom frame. The block group `flat-bench`; not in the default
/// set.
pub const FLAT_BENCH_UNITS: [Unit; 12] = [
    Unit::Flatten("tiger-1280x800"),
    Unit::Flatten("tiger-2048x2048"),
    Unit::Flatten("paris-1280x800"),
    Unit::Flatten("paris-2048x2048"),
    Unit::Place("tiger-1280x800"),
    Unit::Place("tiger-2048x2048"),
    Unit::Place("paris-1280x800"),
    Unit::Place("paris-2048x2048"),
    Unit::PrepareAlt("tiger-1280x800"),
    Unit::PrepareAlt("tiger-2048x2048"),
    Unit::PrepareAlt("paris-1280x800"),
    Unit::PrepareAlt("paris-2048x2048"),
];

/// Timed frames of a Paris `flat-bench` block (Tiger's take
/// [`FLAT_FRAMES`]): its slowest block, `flatten:paris-2048x2048`, took
/// about 24 ms a frame on an Apple M1 Max, so 401 frames take about
/// 9.6 s and the warm-up up to 2 s more; odd, as the medians need.
pub const FLAT_BENCH_PARIS_FRAMES: usize = 401;

/// Whether `scene` names a bench unit (`{scene}-{W}x{H}`), whose
/// `flatten`, `place` and `prepare-alt` units are the `flat-bench` ones.
///
/// ```
/// use spinext_timing::workloads::is_flat_bench;
/// assert!(is_flat_bench("paris-2048x2048"));
/// assert!(!is_flat_bench("glyph"));
/// ```
pub fn is_flat_bench(scene: &str) -> bool {
    bench::unit_parts(scene).is_some()
}

/// The name of the block of the unit `flatten:{unit}` (a bench unit).
///
/// ```
/// use spinext_timing::workloads::flatten_bench_block;
/// assert_eq!(flatten_bench_block("tiger-1280x800"),
///     "flatten/tiger-1280x800/crate flatten; the zoom frame's fills once at the level of views A and B; back to back");
/// ```
pub fn flatten_bench_block(unit: &str) -> String {
    format!(
        "flatten/{unit}/crate flatten; the zoom frame's fills once at the level of views A and B; \
         back to back"
    )
}

/// The name of the block of the unit `place:{unit}` (a bench unit).
///
/// ```
/// use spinext_timing::workloads::place_bench_block;
/// assert_eq!(place_bench_block("tiger-1280x800"),
///     "place/tiger-1280x800/crate place and transform_flat; zoom views A and B alternating; the fills the demo's build prepares; back to back");
/// ```
pub fn place_bench_block(unit: &str) -> String {
    format!(
        "place/{unit}/crate place and transform_flat; zoom views A and B alternating; the fills \
         the demo's build prepares; back to back"
    )
}

/// The name of the block of the unit `prepare-alt:{unit}` (a bench
/// unit).
///
/// ```
/// use spinext_timing::workloads::prepare_alt_bench_block;
/// assert_eq!(prepare_alt_bench_block("tiger-1280x800"),
///     "prepare-alt/tiger-1280x800/crate prepare; zoom views A and B alternating; the fills the demo's build prepares; back to back");
/// ```
pub fn prepare_alt_bench_block(unit: &str) -> String {
    format!(
        "prepare-alt/{unit}/crate prepare; zoom views A and B alternating; the fills the demo's \
         build prepares; back to back"
    )
}

/// The whole-frame units of the second preparation (design/016, step
/// p3-5a): `frame-flat` and `frame-prepare` of Glyph, Line and
/// Paragraph, in that order. Not in the default set.
pub const FLAT_FRAME_UNITS: [Unit; 6] = [
    Unit::FrameFlat("glyph"),
    Unit::FrameFlat("line"),
    Unit::FrameFlat("paragraph"),
    Unit::FramePrepare("glyph"),
    Unit::FramePrepare("line"),
    Unit::FramePrepare("paragraph"),
];

/// Timed frames of a `frame-flat` or `frame-prepare` block on `cpu`:
/// fewer than [`FLAT_FRAMES`], so that one block on Line stays under
/// about 10 s (a Line frame on `cpu` took about 42 ms on an Apple M1 Max,
/// so 181 frames and the warm-up take about 9 s); odd, as the medians
/// need.
pub const FRAME_CPU_FRAMES: usize = 181;

/// The renderers of a `frame-flat` or `frame-prepare` unit's blocks, in
/// block order, as the block names give them: `cpu`, `simd` at 1
/// thread, `simd` at its default thread count.
pub const FRAME_RENDERERS: [&str; 3] = ["cpu", "simd 1 thread", "simd default threads"];

/// The names of the blocks of the unit `frame-flat:{scene}`, one per
/// renderer of [`FRAME_RENDERERS`].
///
/// ```
/// use spinext_timing::workloads::frame_flat_blocks;
/// assert_eq!(frame_flat_blocks("line")[1],
///     "frame-flat/line/simd 1 thread; crate place and transform_flat; scales 1.0 and 1.1 alternating; rasterize, render the whole surface, release; back to back");
/// ```
pub fn frame_flat_blocks(scene: &str) -> [String; 3] {
    FRAME_RENDERERS.map(|r| {
        format!(
            "frame-flat/{scene}/{r}; crate place and transform_flat; scales 1.0 and 1.1 \
             alternating; rasterize, render the whole surface, release; back to back"
        )
    })
}

/// The names of the blocks of the unit `frame-prepare:{scene}`, one per
/// renderer of [`FRAME_RENDERERS`].
///
/// ```
/// use spinext_timing::workloads::frame_prepare_blocks;
/// assert_eq!(frame_prepare_blocks("glyph")[2],
///     "frame-prepare/glyph/simd default threads; crate prepare; scales 1.0 and 1.1 alternating; rasterize, render the whole surface, release; back to back");
/// ```
pub fn frame_prepare_blocks(scene: &str) -> [String; 3] {
    FRAME_RENDERERS.map(|r| {
        format!(
            "frame-prepare/{scene}/{r}; crate prepare; scales 1.0 and 1.1 alternating; \
             rasterize, render the whole surface, release; back to back"
        )
    })
}

/// The `metal` whole-frame units of the second preparation (D-83 item
/// 2): `frame-flat-metal` and `frame-prepare-metal` of Glyph, Line,
/// Paragraph, Tiger and Paris-30k at 1280 × 800, in that order. The block
/// group `flat-frame-metal`; not in the default set.
pub const FLAT_FRAME_METAL_UNITS: [Unit; 10] = [
    Unit::FrameFlatMetal("glyph"),
    Unit::FrameFlatMetal("line"),
    Unit::FrameFlatMetal("paragraph"),
    Unit::FrameFlatMetal("tiger-1280x800"),
    Unit::FrameFlatMetal("paris-1280x800"),
    Unit::FramePrepareMetal("glyph"),
    Unit::FramePrepareMetal("line"),
    Unit::FramePrepareMetal("paragraph"),
    Unit::FramePrepareMetal("tiger-1280x800"),
    Unit::FramePrepareMetal("paris-1280x800"),
];

/// Timed frames of a Paris `flat-frame-metal` block (the others take
/// [`FLAT_FRAMES`]): a `frame-prepare-metal:paris-1280x800` frame took
/// about 45 ms on an Apple M1 Max (`frame-flat-metal:` about 38 ms), so
/// 341 frames take about 15 s; odd, as the medians need.
pub const FRAME_METAL_PARIS_FRAMES: usize = 341;

/// The name of the block of the unit `frame-flat-metal:{scene}`
/// (`flattened`) or `frame-prepare-metal:{scene}`.
///
/// ```
/// use spinext_timing::workloads::frame_metal_block;
/// assert_eq!(frame_metal_block("line", true),
///     "frame-flat-metal/line/metal in place T16; crate place and transform_flat; scales 1.0 and 1.1 alternating; rasterize, render the whole surface, wait, release; back to back");
/// assert_eq!(frame_metal_block("tiger-1280x800", false),
///     "frame-prepare-metal/tiger-1280x800/metal in place T16; crate prepare; zoom views A and B alternating; the fills the demo's build prepares; rasterize, render the whole surface, wait, release; back to back");
/// ```
pub fn frame_metal_block(scene: &str, flattened: bool) -> String {
    let (unit, prep) = if flattened {
        ("frame-flat-metal", "crate place and transform_flat")
    } else {
        ("frame-prepare-metal", "crate prepare")
    };
    let frames = if is_flat_bench(scene) {
        "zoom views A and B alternating; the fills the demo's build prepares"
    } else {
        "scales 1.0 and 1.1 alternating"
    };
    format!(
        "{unit}/{scene}/metal in place T16; {prep}; {frames}; rasterize, render the whole \
         surface, wait, release; back to back"
    )
}

/// The scenes of the block group `flat-frame-gpu` (design/017 step g5):
/// the five of [`FLAT_FRAME_METAL_UNITS`] and Tiger and Paris-30k at
/// 2048 × 2048.
pub const FLAT_FRAME_GPU_SCENES: [&str; 7] = [
    "glyph",
    "line",
    "paragraph",
    "tiger-1280x800",
    "paris-1280x800",
    "tiger-2048x2048",
    "paris-2048x2048",
];

/// The units of design/017 step g5: `frame-flat-metal` of each scene of
/// [`FLAT_FRAME_GPU_SCENES`], then `frame-prepare-metal`, then
/// `frame-gpuflat-metal` of each, so that the three kinds are timed in one
/// run. The block group `flat-frame-gpu`; not in the default
/// set. The first ten are [`FLAT_FRAME_METAL_UNITS`]'s units, the same
/// blocks.
pub const FLAT_FRAME_GPU_UNITS: [Unit; 21] = [
    Unit::FrameFlatMetal("glyph"),
    Unit::FrameFlatMetal("line"),
    Unit::FrameFlatMetal("paragraph"),
    Unit::FrameFlatMetal("tiger-1280x800"),
    Unit::FrameFlatMetal("paris-1280x800"),
    Unit::FrameFlatMetal("tiger-2048x2048"),
    Unit::FrameFlatMetal("paris-2048x2048"),
    Unit::FramePrepareMetal("glyph"),
    Unit::FramePrepareMetal("line"),
    Unit::FramePrepareMetal("paragraph"),
    Unit::FramePrepareMetal("tiger-1280x800"),
    Unit::FramePrepareMetal("paris-1280x800"),
    Unit::FramePrepareMetal("tiger-2048x2048"),
    Unit::FramePrepareMetal("paris-2048x2048"),
    Unit::FrameGpuFlatMetal("glyph"),
    Unit::FrameGpuFlatMetal("line"),
    Unit::FrameGpuFlatMetal("paragraph"),
    Unit::FrameGpuFlatMetal("tiger-1280x800"),
    Unit::FrameGpuFlatMetal("paris-1280x800"),
    Unit::FrameGpuFlatMetal("tiger-2048x2048"),
    Unit::FrameGpuFlatMetal("paris-2048x2048"),
];

/// Timed frames of a `paris-2048x2048` block of `flat-frame-gpu` (the
/// other Paris blocks take [`FRAME_METAL_PARIS_FRAMES`], Tiger's and the
/// text scenes' [`FLAT_FRAMES`]): a `frame-prepare-metal:paris-2048x2048`
/// frame took about 59 ms on an Apple M1 Max in one unjudged run
/// (`frame-flat-metal:` about 54 ms, `frame-gpuflat-metal:` about 44 ms),
/// so 251 frames take about 15 s; odd, as the medians need.
pub const FRAME_METAL_PARIS_2048_FRAMES: usize = 251;

/// The name of the block of the unit `frame-gpuflat-metal:{scene}`:
/// [`frame_metal_block`]'s frame, its fills drawn through `FlatRenderer`.
///
/// ```
/// use spinext_timing::workloads::frame_gpuflat_block;
/// assert_eq!(frame_gpuflat_block("line"),
///     "frame-gpuflat-metal/line/metal in place T16; FlatRenderer place_figures and rasterize_placed_all, paths uploaded at setup; scales 1.0 and 1.1 alternating; rasterize, render the whole surface, wait, release; back to back");
/// assert_eq!(frame_gpuflat_block("paris-2048x2048"),
///     "frame-gpuflat-metal/paris-2048x2048/metal in place T16; FlatRenderer place_figures and rasterize_placed_all, paths uploaded at setup; zoom views A and B alternating; the fills the demo's build prepares; rasterize, render the whole surface, wait, release; back to back");
/// ```
pub fn frame_gpuflat_block(scene: &str) -> String {
    let rest = frame_metal_block(scene, true);
    let rest = rest
        .strip_prefix("frame-flat-metal")
        .and_then(|r| r.split_once("crate place and transform_flat"))
        .expect("frame_metal_block's unit and preparation");
    format!(
        "frame-gpuflat-metal{}FlatRenderer place_figures and rasterize_placed_all, paths \
         uploaded at setup{}",
        rest.0, rest.1
    )
}

/// The units of one more chain's cost (design/017's experiment before
/// the build, item 3): `frame-chains-base` and `frame-chains-plus1` of
/// Tiger and Paris-30k at 1280 × 800, in that order. The block group
/// `flat-frame-chains`; not in the default set.
pub const FLAT_FRAME_CHAINS_UNITS: [Unit; 4] = [
    Unit::FrameChainsBase("tiger-1280x800"),
    Unit::FrameChainsPlus("tiger-1280x800"),
    Unit::FrameChainsBase("paris-1280x800"),
    Unit::FrameChainsPlus("paris-1280x800"),
];

/// The name of the block of the unit `frame-chains-plus1:{scene}`
/// (`plus`) or `frame-chains-base:{scene}`: [`frame_metal_block`]'s frame
/// of `frame-flat-metal` with the piece capacity named.
///
/// ```
/// use spinext_timing::workloads::frame_chains_block;
/// assert_eq!(frame_chains_block("paris-1280x800", true),
///     "frame-chains-plus1/paris-1280x800/metal in place T16; crate place and transform_flat; zoom views A and B alternating; the fills the demo's build prepares; rasterize, render the whole surface, wait, release; back to back; piece capacity forced to one more chain per view");
/// assert_eq!(frame_chains_block("tiger-1280x800", false),
///     "frame-chains-base/tiger-1280x800/metal in place T16; crate place and transform_flat; zoom views A and B alternating; the fills the demo's build prepares; rasterize, render the whole surface, wait, release; back to back; piece capacity 2^21");
/// ```
pub fn frame_chains_block(scene: &str, plus: bool) -> String {
    let (unit, capacity) = if plus {
        (
            "frame-chains-plus1",
            "piece capacity forced to one more chain per view",
        )
    } else {
        ("frame-chains-base", "piece capacity 2^21")
    };
    let rest = frame_metal_block(scene, true);
    let rest = rest
        .strip_prefix("frame-flat-metal")
        .expect("frame_metal_block's unit");
    format!("{unit}{rest}; {capacity}")
}

/// The subcommand `spinext-timing flat-counts --out DIR [--scenes
/// LIST]` (design/017's experiment before the build, item 2, CPU only):
/// R by brute force against the sweep on every path, then per scene and
/// view the actual pieces and items against the bounds P, P' and I, the
/// chains each cuts, place-item candidates, culling, refusals and norms;
/// `DIR/counts.tsv` and `DIR/r.tsv`. Returns the lines to print; an
/// error for bad arguments (`Err((2, ...))`) or a failed check
/// (`Err((1, ...))`: a bound below an actual count, R's methods
/// disagreeing).
#[cfg(target_os = "macos")]
pub fn flat_counts(args: &[String]) -> Result<Vec<String>, (u8, String)> {
    let parsed = flat_bench::counts::parse_counts_args(args).map_err(|e| (2, e))?;
    flat_bench::counts::run_counts(&parsed).map_err(|e| (1, e))
}

/// The subcommand `spinext-timing app-counts <damage|text|ratios> --out
/// DIR ...` (design/020 sections 1 and 2, CPU only), with the feature
/// `app-blocks`. `damage [--s2 FILE]`: `DIR/damage.tsv`,
/// `DIR/depth.tsv` and `DIR/damage-summary.tsv` over S2's nine
/// recordings at Glyph, Line and Paragraph. `text`: `DIR/quality.tsv` and
/// `DIR/concat.tsv` on the text page at sixteen ems. `ratios --data DIR`:
/// `DIR/ratios.tsv` from a comparison's two `samples.tsv` (section 7).
/// Returns the lines to print;
/// an error for bad arguments (`Err((2, ...))`) or a failed check
/// (`Err((1, ...))`: with `--s2 FILE`, a frame's instances, damaged
/// pixels or `own_tiles` not the file's).
///
/// READING: the entry point and its result as [`flat_counts`]'s (design/020
/// section 1: "CPU only as `flat-counts`"); the design names the command,
/// not the function.
#[cfg(all(target_os = "macos", feature = "app-blocks"))]
pub fn app_counts(args: &[String]) -> Result<Vec<String>, (u8, String)> {
    if args.first().map(String::as_str) == Some("text") {
        let parsed = app_counts::parse_text_args(&args[1..]).map_err(|e| (2, e))?;
        return app_counts::run_text(&parsed);
    }
    if args.first().map(String::as_str) == Some("ratios") {
        let parsed = app_counts::parse_ratios_args(&args[1..]).map_err(|e| (2, e))?;
        return app_counts::run_ratios(&parsed);
    }
    let parsed = app_counts::parse_args(args).map_err(|e| (2, e))?;
    app_counts::run(&parsed)
}

/// The name of the block of the unit `flatten:{scene}`.
///
/// ```
/// use spinext_timing::workloads::flatten_block;
/// assert_eq!(flatten_block("line"),
///     "flatten/line/crate flatten; every fill at its level for scale 1.1; back to back");
/// ```
pub fn flatten_block(scene: &str) -> String {
    format!("flatten/{scene}/crate flatten; every fill at its level for scale 1.1; back to back")
}

/// The name of the block of the unit `place:{scene}`.
///
/// ```
/// use spinext_timing::workloads::place_block;
/// assert_eq!(place_block("line"),
///     "place/line/crate place and transform_flat; scales 1.0 and 1.1 alternating; every fill in order; back to back");
/// ```
pub fn place_block(scene: &str) -> String {
    format!(
        "place/{scene}/crate place and transform_flat; scales 1.0 and 1.1 alternating; every \
         fill in order; back to back"
    )
}

/// The name of the block of the unit `prepare-alt:{scene}`.
///
/// ```
/// use spinext_timing::workloads::prepare_alt_block;
/// assert_eq!(prepare_alt_block("line"),
///     "prepare-alt/line/crate prepare; scales 1.0 and 1.1 alternating; every fill in order; back to back");
/// ```
pub fn prepare_alt_block(scene: &str) -> String {
    format!(
        "prepare-alt/{scene}/crate prepare; scales 1.0 and 1.1 alternating; every fill in \
         order; back to back"
    )
}

/// The name of the `xform` block of `points` points.
///
/// ```
/// use spinext_timing::workloads::xform_block;
/// assert_eq!(xform_block(73_709),
///     "xform/73709 points/integer and float transform kernels; alternating command buffers; back to back");
/// ```
pub fn xform_block(points: u32) -> String {
    format!(
        "xform/{points} points/integer and float transform kernels; alternating command \
         buffers; back to back"
    )
}

/// The start of a `churn` block's name: `churn/{scene}/...`.
pub const CHURN_PREFIX: &str = "churn/";

/// The name of the `churn` block of `scene`.
///
/// ```
/// use spinext_timing::workloads::churn_block;
/// assert_eq!(churn_block("line"),
///     "churn/line/metal in place 640x400; one fill rasterized, the last released; double-buffered; back to back");
/// ```
pub fn churn_block(scene: &str) -> String {
    format!(
        "{CHURN_PREFIX}{scene}/metal in place 640x400; one fill rasterized, the last released; \
         double-buffered; back to back"
    )
}

/// The typing recording's steps timed, as `s4-timing.md` item 1 times
/// them (`spinext-metal/examples/timing.rs`, `STEPS`).
pub const TYPING_STEPS: [usize; 3] = [1, 15, 29];

/// Frames of the typing recording, frame 0 the start, as item 1 records
/// it (`timing.rs`, `FRAMES`): one character typed per step.
pub const TYPING_FRAMES: usize = 30;

/// The 640 × 400 damage of a `width` × `height` surface as
/// `[x0, y0, x1, y1]`: the rectangle the timing programs use
/// (`spinext-metal/examples/timing.rs`, `window_damage`; `spinext-simd`'s
/// "window"), a quarter of the surface at a third of its width and height
/// plus one. A pure function.
///
/// ```
/// use spinext_timing::workloads::window_damage;
/// assert_eq!(window_damage(1280, 800), [427, 267, 1067, 667]);
/// ```
pub fn window_damage(width: u32, height: u32) -> [i32; 4] {
    let (w, h) = (width as i32, height as i32);
    [w / 3 + 1, h / 3 + 1, w / 3 + 1 + w / 2, h / 3 + 1 + h / 2]
}

/// The subject of a `typing` block: `typing-{granularity}-step{step}`,
/// as item 1 names the configuration's scene.
///
/// ```
/// use spinext_timing::workloads::typing_subject;
/// assert_eq!(typing_subject("line", 15), "typing-line-step15");
/// ```
pub fn typing_subject(granularity: &str, step: usize) -> String {
    format!("typing-{granularity}-step{step}")
}

/// The name of a retained render block of the `damage` and `typing`
/// units: `render/{subject}/retained {damage}; b2b warm; sampled` (or
/// `no markers`), as the stage set names its retained whole-surface
/// blocks. `damage` is `640x400` or `step damage`.
///
/// ```
/// use spinext_timing::workloads::retained_block;
/// assert_eq!(retained_block("glyph-rounded", "640x400", true),
///     "render/glyph-rounded/retained 640x400; b2b warm; sampled");
/// assert_eq!(retained_block("typing-glyph-step1", "step damage", false),
///     "render/typing-glyph-step1/retained step damage; b2b warm; no markers");
/// ```
pub fn retained_block(subject: &str, damage: &str, sampled: bool) -> String {
    let markers = if sampled { "sampled" } else { "no markers" };
    format!("render/{subject}/retained {damage}; b2b warm; {markers}")
}

/// The `damage` blocks' damage label in [`retained_block`].
pub const DAMAGE_640X400: &str = "640x400";
/// The `typing` blocks' damage label in [`retained_block`].
pub const DAMAGE_STEP: &str = "step damage";

/// Timed frames of a `prepare` or `prepare-reused` block
/// ([`Unit::Prepare`]), as many as a back-to-back whole-frame block's.
pub const PREPARE_FRAMES: usize = B2B_FULL_FRAMES;

/// The start of a `prepare` block's name: `prepare/{scene}/...`.
pub const PREPARE_PREFIX: &str = "prepare/";

/// The start of a `prepare-reused` block's name:
/// `prepare-reused/{scene}/...`.
pub const PREPARE_REUSED_PREFIX: &str = "prepare-reused/";

/// The names of the blocks of the unit `prepare:{scene}`
/// ([`Unit::Prepare`]), in the order it runs them: the one-shot
/// function's `prepare` block, then the `prepare-reused` block, which
/// holds one `spinext_core::Preparer` for the block.
///
/// ```
/// use spinext_timing::workloads::prepare_blocks;
/// assert_eq!(prepare_blocks("line"), [
///     "prepare/line/crate prepare; every fill in order; back to back",
///     "prepare-reused/line/crate Preparer reused; every fill in order; back to back",
/// ]);
/// ```
pub fn prepare_blocks(scene: &str) -> [String; 2] {
    [
        format!("{PREPARE_PREFIX}{scene}/crate prepare; every fill in order; back to back"),
        format!(
            "{PREPARE_REUSED_PREFIX}{scene}/crate Preparer reused; every fill in order; back to \
             back"
        ),
    ]
}

/// Timed frames of a back-to-back whole-frame block ([`Unit::B2bFull`]),
/// as many as a paced full-redraw block's by default.
pub const B2B_FULL_FRAMES: usize = 241;

/// The start of a paced full-redraw block's name:
/// `paced-full/{scene}/...`.
pub const PACED_FULL_PREFIX: &str = "paced-full/";
/// The start of a back-to-back whole-frame block's name:
/// `b2b-full/{scene}/...`, its paced counterpart's with `paced` replaced.
pub const B2B_FULL_PREFIX: &str = "b2b-full/";

/// `units` rotated left by `rotation` (modulo their number): the order
/// of a run, rotated from run to run.
///
/// ```
/// use spinext_timing::workloads::{rotated, Unit};
/// let u = [Unit::Flush, Unit::StagePaced, Unit::Paced("line")];
/// assert_eq!(rotated(&u, 4), vec![Unit::StagePaced, Unit::Paced("line"), Unit::Flush]);
/// ```
pub fn rotated(units: &[Unit], rotation: usize) -> Vec<Unit> {
    if units.is_empty() {
        return Vec::new();
    }
    let k = rotation % units.len();
    units[k..].iter().chain(&units[..k]).copied().collect()
}

/// `blocks` in the order a unit of design/020's groups runs them
/// (section 7): as listed when `rotation` ([`Params::rotation`]) is
/// even, reversed when it is odd.
///
/// READING: one helper for every such group; the design states the rule,
/// not where it lives.
pub fn ordered_blocks<T>(blocks: Vec<T>, rotation: usize) -> Vec<T> {
    let mut blocks = blocks;
    if rotation % 2 == 1 {
        blocks.reverse();
    }
    blocks
}

/// The workloads' parameters (design/009's defaults).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Surface width, pixels. Default 1280.
    pub width: u32,
    /// Surface height, pixels. Default 800.
    pub height: u32,
    /// Tile size T: 4, 8 or 16. Default 16.
    pub tile: u32,
    /// The paced full redraw's period, nanoseconds. Default 8,333,333
    /// (120 Hz); 16,666,667 selects S4's 60 Hz.
    pub period_ns: u64,
    /// Timed samples of a b2b block, and of the stage set's 16.7 ms
    /// blocks. Default 31.
    pub b2b_samples: usize,
    /// Timed frames of a paced full-redraw block. Default 241.
    pub paced_frames: usize,
    /// Warm-up frames of a paced full-redraw block, at its cadence.
    /// Default 120.
    pub paced_warmup: usize,
    /// One frame slot in every `probe_every` of a paced block is a probe
    /// slot. Default 30.
    pub probe_every: u32,
    /// The GPU probe's work factor: 1, 2 or 4. Default 1.
    pub probe_factor: u32,
    /// The busy loop's fraction ([`busy`], a test aid): 0 (default) for
    /// none, else above 0 and at most [`busy::MAX_FRACTION`].
    pub busy_fraction: f64,
    /// A diagnosis aid for profiling (`run --bench-only KIND`): the
    /// `bench` units run only this kind's block without markers. `None`
    /// (default): every kind, both blocks.
    pub bench_only: Option<bench::BenchKind>,
    /// With `bench_only`, the `bench` units run the kind's block with
    /// markers too (`run --bench-markers`). The `windows` and `cards` units
    /// then run one more block of each kind, with markers, with or without
    /// `bench_only`. Default false.
    pub bench_markers: bool,
    /// The units that take it ([`Unit::takes_image_form`]) draw every frame
    /// with the image form of `metal`'s composite, as a frame with an image
    /// is drawn (`run --image-form`, design/024 prediction 4). Default
    /// false.
    pub image_form: bool,
    /// What covers the surface in the `image-cover` blocks
    /// (`run --cover`). `None` (default): [`bench::Cover::Fill`].
    pub cover: Option<bench::Cover>,
    /// The runs already in the output directory: the value [`rotated`]
    /// takes for the run (design/020 sections 1 and 7). Read by the
    /// groups of design/020 only, through [`ordered_blocks`]; not written
    /// into the run's `params` item. Default 0.
    pub rotation: usize,
    /// What the run does with a trace (`run --trace`, `--trace-discard`;
    /// design/021). Default [`TraceMode::Off`].
    pub trace: TraceMode,
    /// The events a thread's trace buffer holds (`--trace-events`).
    /// Default [`TRACE_EVENTS`].
    pub trace_events: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            width: 1280,
            height: 800,
            tile: 16,
            period_ns: 8_333_333,
            b2b_samples: 31,
            paced_frames: 241,
            paced_warmup: 120,
            probe_every: 30,
            probe_factor: 1,
            busy_fraction: 0.0,
            bench_only: None,
            bench_markers: false,
            image_form: false,
            cover: None,
            rotation: 0,
            trace: TraceMode::Off,
            trace_events: TRACE_EVENTS,
        }
    }
}

/// The stage set's paced blocks' period, as `stage_timing.rs`: 16.7 ms.
pub const STAGE_PACED_PERIOD_NS: u64 = 16_667_000;
/// The stage set's paced blocks' warm-up frames, as `stage_timing.rs`.
pub const STAGE_PACED_WARMUP: usize = 30;

/// One timed sample of a block (a frame, or one run of a stage's
/// command buffers) as observed: its rows' values and the per-sample
/// items, each read outside the timed region.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameObs {
    /// The sample's index within the block, from 0.
    pub sample: u32,
    /// The rows' values, microseconds, in the block's row order.
    pub rows: Vec<(String, f64)>,
    /// Wall start, Mach ticks.
    pub wall_start: u64,
    /// Wall end, Mach ticks.
    pub wall_end: u64,
    /// The measuring thread's CPU time over the sample, nanoseconds.
    pub thread_cpu_ns: Option<u64>,
    /// The CPU at the start.
    pub cpu_start: Option<u32>,
    /// The CPU at the end.
    pub cpu_end: Option<u32>,
    /// The process's CPU time before the sample (paced blocks only).
    pub process_start: Option<ProcessCpuTime>,
    /// The process's CPU time after the sample (paced blocks only).
    pub process_end: Option<ProcessCpuTime>,
    /// The render's command buffer's `GPUStartTime` and `GPUEndTime`,
    /// host seconds; `None` for a sample with no recorded render.
    pub gpu: Option<(f64, f64)>,
}

/// When a calibration probe ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeWhen {
    /// Before the block's warm-up.
    Before,
    /// After its last timed sample.
    After,
    /// In a probe slot of a paced block.
    Cadence,
}

impl ProbeWhen {
    /// `before`, `after` or `cadence`.
    pub fn name(self) -> &'static str {
        match self {
            ProbeWhen::Before => "before",
            ProbeWhen::After => "after",
            ProbeWhen::Cadence => "cadence",
        }
    }
}

/// One calibration probe: the fixed CPU loop timed by thread CPU time,
/// then the GPU kernel timed by its command buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeObs {
    /// When it ran.
    pub when: ProbeWhen,
    /// Its index among the block's probes of the same `when`, from 0.
    pub index: u32,
    /// The fixed loop's thread CPU time, nanoseconds.
    pub cpu_loop_ns: Option<u64>,
    /// The kernel's command buffer's `GPUStartTime` and `GPUEndTime`,
    /// host seconds.
    pub gpu: Option<(f64, f64)>,
    /// Wall start of the whole probe (loop and kernel), Mach ticks.
    pub wall_start: u64,
    /// Wall end of the whole probe, Mach ticks.
    pub wall_end: u64,
}

/// What one block yielded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockResult {
    /// The block's name, as `samples.tsv`'s `block`.
    pub name: String,
    /// Its timed samples.
    pub frames: Vec<FrameObs>,
    /// Its calibration probes.
    pub probes: Vec<ProbeObs>,
    /// Block-level items for `runs.tsv`, each written as the column
    /// `{block}::{name}`, in this order when present (the workload's own
    /// first, then the host's):
    ///
    /// - `pixels`: the pixel check, free text (`equal to cpu`, or what a
    ///   block with no frame checked);
    /// - `note`: a workload's free text (the flush blocks' sizes, before
    ///   the host's items; the retained render blocks' key counts, after
    ///   them);
    /// - `fills`, `output_segments`, `outputs_sha256` (the `prepare`
    ///   blocks): the fills prepared each frame, the segments they give,
    ///   and the SHA-256 of the outputs (each fill's rule and segments, in
    ///   order), which `compare` checks equal between two builds;
    /// - the `flatten` blocks: `fills`, `stored_segments`,
    ///   `flatten_errors` and `outputs_sha256` (over the flattened
    ///   paths); the `place` and `prepare-alt` blocks: `fills`,
    ///   `stored_segments` (`place` only), `output_segments_{s}` and
    ///   `outputs_sha256_{s}` for each scale `s` (`1.0`, `1.1`),
    ///   `outputs_sha256` (over both scales' outputs, 1.0 first), and
    ///   (`place` only) `refused_{s}` and `errors_{s}`, the fills that
    ///   took the first preparation, by refusal kind and by error;
    /// - the `frame-flat` and `frame-prepare` blocks: `pixels` (`equal
    ///   to cpu at both scales`), `fills`, `timed_frames`, `threads` (the
    ///   renderer's worker threads, 1 for `cpu`), `output_segments_{s}`,
    ///   (`frame-flat` only) `refused_{s}` and `errors_{s}` as the
    ///   `place` blocks', `pixels_sha256_{s}` (the SHA-256 of the rendered
    ///   pixels) and (`frame-flat` only) `pixels_differing_{s}`, the
    ///   pixels of `cpu`'s frame that differ between the fills prepared
    ///   by `place` and `transform_flat` and by `prepare`, each for scales
    ///   `s` `1.0` and `1.1`;
    /// - the `bench-tiles` blocks: the `bench` blocks' items, then `tile`
    ///   (its pixels) and per steady frame `key_passes`, `sort_passes`,
    ///   `key_capacity` and `tiles_repeated`, read from the renderer's key
    ///   log as `candidates` is; the T16 block of a kind gains
    ///   `skipped_T{n}`, the error's text, for a tile size whose pixel
    ///   check failed;
    /// - the `frame-flat-metal` and `frame-prepare-metal` blocks:
    ///   `pixels` (`equal to simd from the same fills, at both scales or
    ///   views`), `note`, `fills` (text scenes) or `fills_{v}` and
    ///   `fills_clipped_{v}` and `level` (bench scenes), `stored_segments`
    ///   (`frame-flat-metal` only), `timed_frames`, `output_segments_{s}`,
    ///   (`frame-flat-metal` only) `refused_{s}` and `errors_{s}`, and
    ///   `pixels_sha256_{s}`, for scales `1.0` and `1.1` or views `A` and
    ///   `B`;
    /// - the `frame-chains-base` and `frame-chains-plus1` blocks: the
    ///   `frame-flat-metal` block's items, then `piece_capacity`,
    ///   `chains_A` and `chains_B` (the chains each view's flush cuts,
    ///   checked against the renderer's flush log), and in
    ///   `frame-chains-plus1` `chains_A_at_2^21` and `chains_B_at_2^21`;
    /// - the `frame-gpuflat-metal` blocks (design/017 step g5): `pixels`
    ///   (`equal to simd from place and transform_flat on the same
    ///   flattened paths, at both scales or views`), the
    ///   `frame-flat-metal` block's `note`, `fills` or `fills_{v}`,
    ///   `fills_clipped_{v}` and `level`, `stored_segments` and
    ///   `timed_frames`; `uploaded_paths`; then per scale or view `s`:
    ///   `placed_fills_{s}`, `refused_{s}` and `errors_{s}` (the fills
    ///   that took the first preparation, as the `frame-flat-metal`
    ///   block's), `pieces_bound_{s}` and `items_bound_{s}` (Σ P and Σ I
    ///   of the placed fills), and from the flush log of one frame drawn
    ///   before timing `flush_fills_{s}`, `flat_fills_{s}`,
    ///   `flat_chains_{s}`, `chains_{s}`, `cpu_fallback_fills_{s}` (placed
    ///   fills the renderer transformed on the CPU), `dispatches_{s}` and
    ///   `command_buffers_{s}`; `pixels_sha256_{s}`; after the host's
    ///   items, `bound_overflows`, the renderer's counter after the block
    ///   (0, else the block is an error);
    /// - the `bench-second` blocks (design/017 step g7): the `bench`
    ///   blocks' items (`pixels` naming the reference under the second
    ///   preparation), then for each frame `v` of the pixel check (`A`,
    ///   `B`, `A2`), from its `SecondBuilt`: `level_{v}`,
    ///   `fills_placed_{v}`, `segments_placed_{v}`, `fills_refused_{v}`,
    ///   `paths_uploaded_{v}`, `flats_released_{v}`, `flats_held_{v}` and
    ///   `flat_bytes_held_{v}`; then `bound_overflows`, the renderer's
    ///   counter after a `flush()` that follows the check, before the
    ///   timed frames;
    /// - with [`Params::image_form`], the blocks of the units that take it
    ///   and draw frames: `composite_form`, `image`, read from the renderer
    ///   after the pixel check;
    /// - the `image-cover` blocks: `pixels`, `note`, `cover`
    ///   ([`bench::Cover::name`]), `composite_form` (`plain` or `image`), and
    ///   for each steady frame `fills_in_view` (without the cover),
    ///   `candidates`, `keys` (the render's keys) and `keys_skipped` (those
    ///   under the cover, all but one a tile);
    /// - the `windows` and `cards` blocks: `pixels`; `untimed`, the work done
    ///   for the frames outside their timed part; then a value for each
    ///   frame of the pixel check, joined by commas. `windows`: `change`, what a frame
    ///   changes, `instances`, `groups`, `fills`, `rasters_made`,
    ///   `rasters_held`, `candidates`, `keys_skipped`, `key_passes`; and
    ///   after the host's items, over every frame run after the check,
    ///   `run_frames` and `run_rasters_made`.
    ///   `cards`: `instances`, `cards`, `shadows`, `shadow_images_made`,
    ///   `shadow_passes`, `card_rasters_made`, `panel_rasters_made`,
    ///   `blurs_made`, `blur_inputs_rendered`, `blur_input_tiles`, `blur_halvings`,
    ///   `copies`, `shadow_bytes`, `blur_bytes`, `blur_scratch_bytes`,
    ///   `candidates`, `keys_skipped`, `cpu_diff_px`, `cpu_diff_over_1_px`,
    ///   `cpu_diff_max`; and after the host's items, as above, `run_frames`,
    ///   `run_blurs_made`, `run_blur_inputs_rendered`, `run_shadow_passes`,
    ///   `run_card_rasters_made`, `run_panel_rasters_made` and `run_copies`;
    /// - `time_constraint_set` (V2): the policy set, `{policy} (set)` or
    ///   `{policy} ({error})`;
    /// - `workgroup_join` (V2, paced): `joined` or the error;
    /// - `warmup_frames`: warm-up frames run, a count;
    /// - paced blocks only ([`grid`]): `period_ns`, the period in
    ///   nanoseconds; `slots`, the slots elapsed (taken or skipped, to the
    ///   first slot not decided); `probe_slots`, the probe slots among
    ///   them; `probes_run`, the cadence probes run; `probes_deferred`,
    ///   those run late for a skipped probe slot; `skipped_slots`, the
    ///   slots that carried nothing; `missed_frames`, timed frames (not
    ///   warm-up) that ended after their slot's end; each a count;
    /// - display-paced blocks (the window) have the paced blocks' items,
    ///   `period_ns` the display mode's period that sets the slots, and
    ///   `missed_frames` the timed frames whose present ended after their
    ///   update's `targetTimestamp` ([`display`]); then
    ///   `display_updates`, the updates taken; `late_updates`, those
    ///   taken after their `targetTimestamp` and skipped;
    ///   `stale_updates`, those ignored (a slot already decided);
    ///   `display_period_median_us`, the median difference of consecutive
    ///   updates' target presentation times, microseconds, one decimal;
    /// - `workgroup_interval_errors` (V2, paced): intervals that failed to
    ///   start or finish, a count;
    /// - `busy_loop` (with `--busy-loop` only): how the block's spin is
    ///   sized and the spans that spun, as [`busy::plan_item`] writes it;
    /// - `frames`: timed samples, a count;
    /// - `p_share`: the P cores' share of the process's CPU time over the
    ///   block, four decimals, `-` with no CPU time, or `unavailable`;
    /// - `qos`, `time_constraint`: the thread's QoS class and policy read
    ///   back at the block's end (the policy as `default ({value})` when
    ///   the kernel's default);
    /// - `time_constraint_left`, `qos_left` (V2): the policy and class
    ///   after the standard policy was set again, each with the result of
    ///   setting it.
    pub items: Vec<(String, String)>,
}

/// The `samples.tsv` rows of `frames`, one per frame and row, in frame
/// order: `value_us` the row's value; the core types from `core_map`;
/// `process_cpu_ns` and `process_p_cpu_ns` the differences of the
/// process's CPU times when both are present; GPU start and end when the
/// frame has them. A pure function.
///
/// ```
/// use spinext_timing::workloads::{frame_records, FrameObs};
/// let f = FrameObs { rows: vec![("wall".into(), 5.0)], wall_start: 1, wall_end: 2, ..FrameObs::default() };
/// let r = frame_records(3, "b", &[f], None);
/// assert_eq!((r[0].run, r[0].row.as_str(), r[0].value_us), (3, "wall", Some(5.0)));
/// ```
pub fn frame_records(
    run: u32,
    block: &str,
    frames: &[FrameObs],
    core_map: Option<&CoreMap>,
) -> Vec<SampleRecord> {
    let core = |cpu: Option<u32>| -> Option<CoreType> { core_map?.core_type(cpu?) };
    let mut out = Vec::new();
    for f in frames {
        let (pcpu, pp) = match (&f.process_start, &f.process_end) {
            (Some(a), Some(b)) => (
                b.total_ns().checked_sub(a.total_ns()),
                b.p_ns().checked_sub(a.p_ns()),
            ),
            _ => (None, None),
        };
        for (row, value) in &f.rows {
            out.push(SampleRecord {
                run,
                block: block.to_string(),
                row: row.clone(),
                sample: f.sample,
                value_us: Some(*value),
                wall_start: Some(f.wall_start),
                wall_end: Some(f.wall_end),
                thread_cpu_ns: f.thread_cpu_ns,
                cpu_start: f.cpu_start,
                cpu_end: f.cpu_end,
                core_start: core(f.cpu_start),
                core_end: core(f.cpu_end),
                process_cpu_ns: pcpu,
                process_p_cpu_ns: pp,
                gpu_start_s: f.gpu.map(|g| g.0),
                gpu_end_s: f.gpu.map(|g| g.1),
                ..SampleRecord::default()
            });
        }
    }
    out
}

/// The `samples.tsv` rows of `probes`: for each probe, rows
/// `probe_{when}_cpu_loop_us` (the loop's thread CPU time),
/// `probe_{when}_gpu_us` (the kernel's command-buffer time, with its GPU
/// start and end) and `probe_{when}_wall_us` (the whole probe's wall
/// time, its ticks converted with `tb`), `when` being `before`, `after`
/// or `cadence`, the sample index the probe's index. A missing
/// measurement gives no row. A pure function.
///
/// ```
/// use spinext_timing::profile::Timebase;
/// use spinext_timing::workloads::{probe_records, ProbeObs, ProbeWhen};
/// let p = ProbeObs { when: ProbeWhen::After, index: 0, cpu_loop_ns: Some(30_000),
///     gpu: Some((1.0, 1.0002)), wall_start: 0, wall_end: 24_000 };
/// let r = probe_records(1, "b", &[p], Timebase { numer: 125, denom: 3 });
/// let rows: Vec<&str> = r.iter().map(|r| r.row.as_str()).collect();
/// assert_eq!(rows, ["probe_after_cpu_loop_us", "probe_after_gpu_us", "probe_after_wall_us"]);
/// assert_eq!(r[0].value_us, Some(30.0));
/// ```
pub fn probe_records(
    run: u32,
    block: &str,
    probes: &[ProbeObs],
    tb: Timebase,
) -> Vec<SampleRecord> {
    let mut out = Vec::new();
    for p in probes {
        let w = p.when.name();
        let base = SampleRecord {
            run,
            block: block.to_string(),
            sample: p.index,
            wall_start: Some(p.wall_start),
            wall_end: Some(p.wall_end),
            ..SampleRecord::default()
        };
        if let Some(ns) = p.cpu_loop_ns {
            out.push(SampleRecord {
                row: format!("probe_{w}_cpu_loop_us"),
                value_us: Some(ns as f64 / 1e3),
                thread_cpu_ns: Some(ns),
                ..base.clone()
            });
        }
        if let Some((s, e)) = p.gpu {
            out.push(SampleRecord {
                row: format!("probe_{w}_gpu_us"),
                value_us: Some((e - s) * 1e6),
                gpu_start_s: Some(s),
                gpu_end_s: Some(e),
                ..base.clone()
            });
        }
        out.push(SampleRecord {
            row: format!("probe_{w}_wall_us"),
            value_us: Some(tb.ticks_to_ns(p.wall_end.saturating_sub(p.wall_start)) as f64 / 1e3),
            ..base
        });
    }
    out
}

/// Mach ticks as host seconds (the clock of `GPUStartTime`).
pub fn ticks_to_seconds(tb: Timebase, ticks: u64) -> f64 {
    tb.ticks_to_ns(ticks) as f64 / 1e9
}

/// Whether a row's GPU start and end lie within its wall span: `None`
/// when it lacks either; else `wall_start <= gpu_start <= gpu_end <=
/// wall_end`, the wall times converted from ticks with `tb`. A pure
/// function.
///
/// ```
/// use spinext_timing::profile::Timebase;
/// use spinext_timing::tsv::SampleRecord;
/// use spinext_timing::workloads::gpu_within_wall;
/// let tb = Timebase { numer: 1, denom: 1 };
/// let r = SampleRecord { wall_start: Some(1_000_000_000), wall_end: Some(2_000_000_000),
///     gpu_start_s: Some(1.2), gpu_end_s: Some(1.9), ..SampleRecord::default() };
/// assert_eq!(gpu_within_wall(&r, tb), Some(true));
/// ```
pub fn gpu_within_wall(r: &SampleRecord, tb: Timebase) -> Option<bool> {
    let (ws, we) = (r.wall_start?, r.wall_end?);
    let (gs, ge) = (r.gpu_start_s?, r.gpu_end_s?);
    let (ws, we) = (ticks_to_seconds(tb, ws), ticks_to_seconds(tb, we));
    Some(ws <= gs && gs <= ge && ge <= we)
}

/// The `summary.tsv` rows of `samples` (any number of runs): one per
/// (block, row) in the order first seen, with the median, quartiles and
/// pooled median of the run medians and samples (`stats`), the share of
/// runs whose median is slow by `slow.row`, and, for rows whose samples
/// carry the process's CPU times (paced blocks), the share of samples
/// whose `core_start` is E among those with one, and the P-core share of
/// the process's CPU time over the samples. A row with `runs` 1 is one
/// run's value. A pure function.
///
/// ```
/// use spinext_timing::stats::SlowThresholds;
/// use spinext_timing::tsv::SampleRecord;
/// use spinext_timing::workloads::summarize;
/// let s = |run, v| SampleRecord { run, block: "b".into(), row: "r".into(),
///     value_us: Some(v), ..SampleRecord::default() };
/// let rows = summarize(&[s(1, 1.0), s(1, 3.0), s(2, 10.0)], &SlowThresholds::default());
/// assert_eq!((rows[0].runs, rows[0].median_us), (2, 10.0));
/// ```
pub fn summarize(samples: &[SampleRecord], slow: &SlowThresholds) -> Vec<SummaryRecord> {
    let mut order: Vec<(String, String)> = Vec::new();
    let mut by_row: BTreeMap<(String, String), Vec<&SampleRecord>> = BTreeMap::new();
    for s in samples {
        let key = (s.block.clone(), s.row.clone());
        let v = by_row.entry(key.clone()).or_default();
        if v.is_empty() {
            order.push(key);
        }
        v.push(s);
    }
    let mut out = Vec::new();
    for key in order {
        let rows = &by_row[&key];
        let mut per_run: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
        for s in rows {
            if let Some(v) = s.value_us {
                per_run.entry(s.run).or_default().push(v);
            }
        }
        let runs: Vec<Vec<f64>> = per_run.into_values().collect();
        let medians = run_medians(&runs);
        let Some(q) = quartiles(&medians) else {
            continue;
        };
        let paced = rows.iter().any(|s| s.process_cpu_ns.is_some());
        let (e_start_share, p_cpu_share) = if paced {
            let with_core: Vec<_> = rows.iter().filter_map(|s| s.core_start).collect();
            let e = (!with_core.is_empty()).then(|| {
                with_core.iter().filter(|&&c| c == CoreType::E).count() as f64
                    / with_core.len() as f64
            });
            let total: u64 = rows.iter().filter_map(|s| s.process_cpu_ns).sum();
            let p: u64 = rows.iter().filter_map(|s| s.process_p_cpu_ns).sum();
            (e, (total > 0).then_some(p as f64 / total as f64))
        } else {
            (None, None)
        };
        out.push(SummaryRecord {
            block: key.0.clone(),
            row: key.1.clone(),
            runs: medians.len() as u32,
            median_us: q.median,
            q1_us: q.q1,
            q3_us: q.q3,
            pooled_median_us: pooled_median(&runs).unwrap_or(q.median),
            slow_share: slow_share(&medians, slow.row),
            e_start_share,
            p_cpu_share,
        });
    }
    out
}

/// The block order of design/020's groups (section 7).
#[cfg(test)]
mod ordered_blocks_tests {
    use super::ordered_blocks;

    /// As listed for an even rotation, reversed for an odd one; one
    /// block or none unchanged.
    ///
    /// Catches: a rotation left by `rotation` (as `rotated` does with
    /// units) in place of a reversal (3 blocks at rotation 1: b c a, not
    /// c b a); the parity inverted (run 0 reversed); the list reversed
    /// at every rotation.
    #[test]
    fn reversed_on_odd_rotations() {
        let listed = vec!["a", "b", "c"];
        for (rotation, want) in [
            (0, ["a", "b", "c"]),
            (1, ["c", "b", "a"]),
            (2, ["a", "b", "c"]),
            (7, ["c", "b", "a"]),
        ] {
            assert_eq!(ordered_blocks(listed.clone(), rotation), want, "{rotation}");
        }
        assert_eq!(ordered_blocks(vec![1], 1), vec![1]);
        assert_eq!(ordered_blocks(Vec::<u8>::new(), 3), Vec::<u8>::new());
    }
}
