// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `baselines` blocks (design/009 goal 6 and step t7, D-90), macOS
//! and feature `baselines` only: the Vello renderers timed on the bench
//! scenes' zoom views, beside Spinext's own `bench` blocks.
//!
//! A unit is a `bench` unit ([`super::bench::BENCH_UNITS`]:
//! `tiger-1280x800`, `tiger-2048x2048`, `paris-1280x800`,
//! `paris-2048x2048`), selected as `--blocks baselines` or
//! `baselines:<unit>` ([`super::BASELINES_UNITS`]). Its scene is read and
//! loaded as the `bench` blocks load it. Each block times the views of
//! `scripted_views(BenchKind::Zoom, ..)`, alternating as the `bench`
//! blocks alternate them, back to back (D-44), with rows `frame_wall` and
//! `frame_cpu` (the measuring thread's). Blocks are named
//! `baselines/<unit>/<renderer>-<frame>` ([`baselines_blocks`]):
//!
//! - renderers ([`RENDERERS`]): `vello_cpu-t1` (`vello_cpu`'s
//!   single-threaded mode), `vello_cpu-t8` (eight worker threads, as
//!   `simd-timing` sets them), `vello_hybrid`, and `vello` (the compute
//!   Vello); offscreen, no window, no read-back in the timed region; the
//!   GPU renderers timed to GPU completion;
//! - frames: `full` (inside the timed region the scene is built from the
//!   translation's entries under the frame's view, every path encoded
//!   anew, and rendered) and, for the compute `vello` only, `retransform`
//!   (the scene's content encoded once before timing in scene
//!   coordinates; per frame `Scene::append(&content, Some(view))` and the
//!   render). `vello_cpu` and `vello_hybrid` record strips in device
//!   space, so a change of transform makes every strip anew: they have no
//!   `retransform` block.
//!
//! The translation ([`translate`]) gives every fill of the scene, in
//! paint order, as an [`Entry::Fill`] with its path, fill rule, colour
//! and the composed transform; a group whose opacity is below 255 is a
//! layer ([`Entry::PushLayer`] before its fills, [`Entry::PopLayer`]
//! after). Nothing is culled. A bench scene's instances clip to the whole
//! surface, which the baselines' surface gives; a group clip is an
//! error.
//!
//! Before timing (not timed) each block's frame at view A is read back
//! once and compared with `cpu`'s frame of the same scene and view
//! ([`pixel_diff`]); the block fails when the share of pixels with a
//! channel differing by more than [`DIFF_CHANNEL`] exceeds
//! [`DIFF_BOUND`]. Items: `diff_mean`, `diff_share_over_32`, `fills`,
//! `paths`, `path_commands` (given to the baseline), `threads`.

use spinext_core::{Color, FillRule, Path, SurfaceSize};
use spinext_testkit::scene::FillId;

// The renderers' crates, named here until their adapters use them.
use {pollster as _, vello as _, vello_cpu as _, vello_hybrid as _, wgpu as _};

use super::host::Host;
use crate::demo::frame::DemoScene;
use crate::demo::view::View;

/// The renderers of a unit's blocks, in block order.
pub const RENDERERS: [&str; 4] = ["vello_cpu-t1", "vello_cpu-t8", "vello_hybrid", "vello"];

/// The largest share of pixels with a channel differing from `cpu`'s by
/// more than [`DIFF_CHANNEL`] that the check before timing accepts.
pub const DIFF_BOUND: f64 = 0.05;

/// A channel difference counted by [`Diff::share_over_32`] is above
/// this.
pub const DIFF_CHANNEL: u8 = 32;

/// The block names of the `baselines` unit `unit` (`{scene}-{W}x{H}`),
/// in the order the unit runs them: for each renderer of [`RENDERERS`]
/// its `full` block, then for `vello` its `retransform` block.
pub fn baselines_blocks(unit: &str) -> Vec<String> {
    let _ = unit;
    todo!("t7b: the baselines blocks' names")
}

/// How two RGBA frames differ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Diff {
    /// The mean absolute difference per channel, 0 to 255.
    pub mean: f64,
    /// The share of pixels with any channel differing by more than
    /// [`DIFF_CHANNEL`], 0 to 1.
    pub share_over_32: f64,
}

/// How `got` differs from `want`, two RGBA buffers of 4 bytes a pixel;
/// `None` when their lengths differ or are not a multiple of 4.
pub fn pixel_diff(got: &[u8], want: &[u8]) -> Option<Diff> {
    let _ = (got, want);
    todo!("t7b: the pixel difference")
}

/// One drawing call of a translated frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry<'a> {
    /// A fill.
    Fill(FillEntry<'a>),
    /// A layer opened before the fills of group `group` (its number in
    /// the scene's frame), whose opacity is below 255.
    PushLayer {
        /// The group's number, 1 to G.
        group: u32,
        /// The group's opacity, 0 to 254.
        opacity: u8,
    },
    /// The layer opened last, closed after the group's fills.
    PopLayer,
}

/// A fill of a translated frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillEntry<'a> {
    /// The scene's fill.
    pub fill: FillId,
    /// Its path, the scene's anchored path in path units.
    pub path: &'a Path,
    /// Its fill rule.
    pub rule: FillRule,
    /// Its colour, straight (not premultiplied) RGBA, each 0 to 1: the
    /// instance's colour with the instance's opacity in alpha.
    pub color: [f32; 4],
    /// The composed transform from path units to pixels, in `kurbo`'s
    /// coefficient order `[a, b, c, d, e, f]`: (x, y) goes to
    /// (a·x + c·y + e, b·x + d·y + f). A path point p of a fill with
    /// anchor a goes where the view puts the scene point a + F·p, F the
    /// fill's transform.
    pub transform: [f64; 6],
}

/// `scene` under `view` as drawing entries in paint order, as the module
/// says; an error for a group clip.
pub fn translate<'a>(scene: &'a DemoScene, view: &View) -> Result<Vec<Entry<'a>>, String> {
    let _ = (scene, view);
    todo!("t7b: the translation")
}

/// `vello_cpu`'s frame of `entries` on a surface of `size` over
/// `background`, as RGBA bytes laid out as `spinext_core::Target`'s:
/// `threads` 1 is `vello_cpu`'s single-threaded mode, n above 1 is n
/// worker threads.
pub fn vello_cpu_frame(
    entries: &[Entry<'_>],
    background: Color,
    size: SurfaceSize,
    threads: u16,
) -> Result<Vec<u8>, String> {
    let _ = (entries, background, size, threads);
    todo!("t7b: vello_cpu's frame")
}

/// `vello_hybrid`'s frame of `entries`, offscreen on its own `wgpu`
/// device, read back, laid out as [`vello_cpu_frame`]'s.
pub fn vello_hybrid_frame(
    entries: &[Entry<'_>],
    background: Color,
    size: SurfaceSize,
) -> Result<Vec<u8>, String> {
    let _ = (entries, background, size);
    todo!("t7b: vello_hybrid's frame")
}

/// The compute `vello`'s frame of `entries`, offscreen on its own `wgpu`
/// device, read back, laid out as [`vello_cpu_frame`]'s.
pub fn vello_frame(
    entries: &[Entry<'_>],
    background: Color,
    size: SurfaceSize,
) -> Result<Vec<u8>, String> {
    let _ = (entries, background, size);
    todo!("t7b: the compute vello's frame")
}

/// The `baselines` unit `unit`: its blocks, as the module says.
pub(super) fn baselines_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let _ = (h, unit);
    todo!("t7b: the baselines blocks")
}
