// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `windows` blocks, macOS and the feature `app-blocks` only: the test
//! kit's desktop ([`MultiApp`]) with [`WINDOWS`] windows, glyph by glyph,
//! `metal` rendering in place, offscreen. A unit ([`super::WINDOWS_UNITS`])
//! carries its surface size; `--size` does not apply.
//!
//! The desktop is the generator's default but for the number of windows:
//! synthetic glyphs, text density 1, seed 1, no rounded corners. Two kinds
//! of frame ([`Kind`]), each block
//! `windows/{WxH}/{kind}; metal in place; {b2b warm|paced 16.7 ms}`:
//!
//! - `window moved`: the top window goes by [`DRAG`] whole pixels a frame;
//! - `page scrolled`: nothing changes but the top list's scroll, by
//!   [`SCROLL`] pixels a frame, from where a row enters at the first step
//!   and leaves at the wave's last ([`first_scroll`]).
//!
//! READING: the scrolled page is the top window's, a list. A document at
//! text density 1 is shorter than its window at 3840 × 2160 and does not
//! scroll there.
//!
//! With `--bench-markers` a kind has a third block, `...; b2b warm;
//! sampled`, whose renderer samples its stages; the others never do.
//!
//! A kind has [`STEPS`] + 1 distinct frames, drawn forth and back
//! ([`tri`]), so that each differs from the one before and every one can be
//! checked. The damage is the whole surface, as the `game` blocks' is.
//!
//! **The timed part** of a frame: the fills with no raster yet are prepared
//! and rasterized together, the instances are given their rasters, the
//! frame is rendered in place and waited for, and the rasters that it does
//! not use are released. **Not timed**, since an application would not do
//! it each frame, and named by the item `untimed`: the generator lays out
//! every window's text again for a scene. The scenes are made at set-up.
//!
//! Rows, microseconds: those of the `game` blocks (`frame_wall`,
//! `frame_cpu`, `prepare_wall`, which here includes giving the instances
//! their rasters, `gpu_flush`, `gpu_frame`); in a `sampled` block then the
//! stage set's (`gpu_cb`, `place`, `sort`, `segment`, `composite`, `span`,
//! `cb_outside_span`, `tick_ratio`).
//!
//! **Before timing** a whole wave, there and back, must equal `cpu`'s of the
//! same scenes byte for byte, frame by frame. Items: `pixels`, `untimed`,
//! `change`; the counts [`NAMES`] of those frames, joined by a comma; the
//! host's; then, over all the frames after the check, warm-up included,
//! `run_frames` and `run_rasters_made`. A block of `window moved` that makes
//! a raster after its first frame is an error.

use std::collections::HashSet;
use std::time::Instant;

use objc2::Message;
use spinext_core::{Frame, RasterId, Rect, Renderer, SurfaceSize, TileSize};
use spinext_metal::renderer::testing::{Hooks, RenderTimes};
use spinext_metal::renderer::{InPlace, MetalRenderer};
use spinext_testkit::multiapp::{
    Config, Granularity, Interaction, MultiApp, Phase, Recording, WindowKind,
};
use spinext_testkit::scene::SceneDesc;

use super::app_text::tri;
use super::game::GamePace;
use super::host::{FrameOut, Frames, Host};
use super::ordered_blocks;
use super::stages::{check_equal, cpu_bytes, gpu_span, measures_of, metal, pixels_item};
use crate::profile;

/// The desktop's windows.
pub(super) const WINDOWS: usize = 8;

/// The wave of a kind's frames turns after this many steps.
pub(super) const STEPS: u64 = 4;

/// What the window moves by in a step, whole pixels: left, so that it does
/// not leave the surface, and down.
const DRAG: [i32; 2] = [-3, 2];

/// What the list scrolls by in a step, pixels.
const SCROLL: i32 = 5;

/// The generator's height of a window's title bar and of a list's row,
/// pixels, as [`first_scroll`] needs them; [`scenes`] checks what follows
/// from them.
const TITLE: i32 = 28;
const ROW: i32 = 56;

/// The surface of the unit `unit` (`1280x800`, ...), a name of
/// [`super::WINDOWS_UNITS`] after `windows:`.
pub(super) fn windows_size(unit: &str) -> Option<SurfaceSize> {
    match unit {
        "1280x800" => Some(SurfaceSize::new(1280, 800)),
        "3840x2160" => Some(SurfaceSize::new(3840, 2160)),
        _ => None,
    }
}

// ----------------------------------------------- shared with `super::cards`

/// How a block of a kind is timed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Timing {
    /// Its frames' pace.
    pub pace: GamePace,
    /// Whether its renderer samples its stages.
    pub sampled: bool,
}

impl Timing {
    /// The end of the block's name.
    pub fn name(self) -> String {
        let sampled = if self.sampled { "; sampled" } else { "" };
        format!("metal in place; {}{sampled}", self.pace.name())
    }
}

/// The blocks of a kind in the listed order: back to back, paced at 60 Hz
/// and, where markers are asked for (`--bench-markers`), back to back with
/// them.
pub(super) fn timings(markers: bool) -> Vec<Timing> {
    let of = |pace, sampled| Timing { pace, sampled };
    let mut all = vec![of(GamePace::B2b, false), of(GamePace::Paced16, false)];
    if markers {
        all.push(of(GamePace::B2b, true));
    }
    all
}

/// The GPU's part of the frame just completed, microseconds.
pub(super) struct Gpu {
    /// The command buffers of all its renders.
    pub renders: f64,
    /// Those before the last, the frame's own: renders into images.
    pub fragments: f64,
    /// Its flushes in command buffers of their own.
    pub flush: f64,
    /// The rows of the frame's own render's stages; none if not sampled.
    pub stages: Vec<(String, f64)>,
    /// From the first render's start to the last one's end, host seconds.
    pub span: Option<(f64, f64)>,
}

impl Gpu {
    /// Takes what `r` recorded of the frame, whose render was waited for.
    pub fn take(r: &mut MetalRenderer, sampled: bool) -> Result<Gpu, String> {
        let times = r.take_render_times();
        let flushes = r.take_flush_times();
        let flush = flushes
            .iter()
            .fold(0.0, |s, e| s + (e.gpu_end - e.gpu_start) * 1e6);
        Self::of(&times, flush, sampled)
    }

    /// [`Self::take`] of the renders `times`, oldest first, and `flush`.
    fn of(times: &[RenderTimes], flush: f64, sampled: bool) -> Result<Gpu, String> {
        let (own, before) = times.split_last().ok_or("no render recorded")?;
        let sum = |t: &[RenderTimes]| t.iter().fold(0.0, |s, t| s + t.gpu_seconds * 1e6);
        let stages = if sampled {
            measures_of(std::slice::from_ref(own))?.rows
        } else {
            Vec::new()
        };
        Ok(Gpu {
            renders: sum(times),
            fragments: sum(before),
            flush,
            stages,
            span: gpu_span(times),
        })
    }
}

/// Items of the counts named `names`, a value for each of `frames`, joined
/// by a comma.
pub(super) fn count_items<const N: usize>(
    names: [&str; N],
    frames: &[[u64; N]],
) -> Vec<(String, String)> {
    let item = |(i, name): (usize, &str)| {
        let values: Vec<String> = frames.iter().map(|c| c[i].to_string()).collect();
        (name.to_string(), values.join(","))
    };
    names.into_iter().enumerate().map(item).collect()
}

// --------------------------------------------------------------- the frames

/// What changes from a frame to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The top window's place.
    Moved,
    /// The top list's scroll.
    Scrolled,
}

impl Kind {
    /// The kinds in the listed order.
    pub const ALL: [Kind; 2] = [Kind::Moved, Kind::Scrolled];

    /// What a block's name says of it.
    fn name(self) -> &'static str {
        match self {
            Kind::Moved => "window moved",
            Kind::Scrolled => "page scrolled",
        }
    }
}

/// The name of the block of `kind` in the unit `unit`.
pub(super) fn windows_name(unit: &str, kind: Kind, timing: Timing) -> String {
    format!("windows/{unit}/{}; {}", kind.name(), timing.name())
}

/// The scroll at which the next row of a list window `height` pixels high
/// is one pixel below its lower edge: a step of [`SCROLL`] shows it.
fn first_scroll(height: i32) -> i32 {
    let shown = height - TITLE;
    (-(shown + 1)).rem_euclid(ROW)
}

/// The distinct frames of `kind` on `size`, each a step after the one
/// before, their damage the whole surface, and the item `change`. For
/// `page scrolled`, every frame but the first must show something of a row
/// that the first does not have.
fn scenes(kind: Kind, size: SurfaceSize) -> Result<(Vec<SceneDesc>, String), String> {
    let mut app = MultiApp::new(Config {
        size,
        windows: WINDOWS,
        granularity: Granularity::Glyph,
        ..Config::default()
    })
    .map_err(|e| format!("the desktop: {e:?}"))?;
    let mut phases = Vec::new();
    let (step, change) = match kind {
        Kind::Moved => {
            let [dx, dy] = DRAG;
            let window = WINDOWS - 1;
            let change = format!("the top window by ({dx}, {dy}) px a frame");
            (Interaction::Drag { window, dx, dy }, change)
        }
        Kind::Scrolled => {
            let window = app.window_of(WindowKind::List).ok_or("no list")?;
            let place = app.window_rects()[window];
            let first = first_scroll(place.y1 - place.y0);
            let scroll = |pixels| Interaction::Scroll { window, pixels };
            phases.push(Phase::new(scroll(first), 1));
            let change = format!(
                "the top list by {SCROLL} px a frame, {first} px down at the least, so that a \
                 row enters at the first step"
            );
            (scroll(SCROLL), change)
        }
    };
    // The frames before the first of the kind's.
    let lead = phases.len();
    phases.push(Phase::new(step, STEPS as usize));
    let Recording { sequence, keys } = app.record(&phases);
    let steps = sequence.steps.into_iter().map(|s| s.scene);
    let all = std::iter::once(sequence.initial).chain(steps);
    let mut scenes: Vec<SceneDesc> = all.skip(lead).collect();
    for scene in &mut scenes {
        scene.frame.damage = vec![Rect::of_surface(size)];
        if scene.frame.groups.iter().any(|g| g.clip.is_some()) {
            // Its fill would need a raster that no instance names.
            return Err("a window with a clip".into());
        }
    }
    let mut pairs = scenes.windows(2);
    if pairs.any(|w| w[0].frame.instances == w[1].frame.instances) {
        return Err(format!("{}: a step that changes nothing", kind.name()));
    }
    if kind == Kind::Scrolled {
        let keys = &keys[lead..];
        let first: HashSet<_> = keys[0].iter().collect();
        for (scene, keys) in scenes.iter().zip(keys).skip(1) {
            let mut entered = (0..keys.len()).filter(|i| !first.contains(&keys[*i]));
            if !entered.any(|i| !scene.instance_bounds(i).is_empty()) {
                return Err(format!("{}: no row enters", kind.name()));
            }
        }
    }
    Ok((scenes, change))
}

/// The items of `frames` frames of `kind`, none of them a block's first,
/// that made `made` rasters; an error if a window moved by whole pixels
/// made one.
fn made_in(kind: Kind, frames: u64, made: u64) -> Result<[(String, String); 2], String> {
    if kind == Kind::Moved && made > 0 {
        return Err(format!("{made} rasters made in {frames} frames, not 0"));
    }
    let items = [("run_frames", frames), ("run_rasters_made", made)];
    Ok(items.map(|(k, v)| (k.to_string(), v.to_string())))
}

/// A block's renderer, the rasters held on it, and the frame number.
struct WindowFrames<'a> {
    r: MetalRenderer,
    /// The distinct frames.
    scenes: &'a [SceneDesc],
    /// By the fill's number: its raster, if held.
    rasters: Vec<Option<RasterId>>,
    /// By the fill's number: the last frame that used it, counted from 1.
    used: Vec<u64>,
    frame: Frame,
    tile: TileSize,
    sampled: bool,
    /// The next frame's number.
    next: u64,
    /// The fills the last frame used, and the rasters it made.
    fills: u64,
    made: u64,
    /// The rasters all the frames made.
    made_ever: u64,
    /// The last frame's render, dropped before the next.
    last: Option<InPlace>,
}

impl<'a> WindowFrames<'a> {
    /// The state before frame 0 of `scenes`, which are not empty.
    fn new(scenes: &'a [SceneDesc], tile: TileSize, sampled: bool) -> Result<Self, String> {
        let mut r = metal("windows")?;
        r.set_probe(sampled)?;
        let numbers = scenes.iter().flat_map(|s| s.fills.keys()).map(|id| id.0);
        let fills = numbers.max().map_or(0, |n| n as usize + 1);
        let first = &scenes.first().ok_or("no scene")?.frame;
        Ok(WindowFrames {
            r,
            scenes,
            rasters: vec![None; fills],
            used: vec![0; fills],
            frame: Frame::new(first.size, first.background),
            tile,
            sampled,
            next: 0,
            fills: 0,
            made: 0,
            made_ever: 0,
            last: None,
        })
    }

    /// Makes the rasters `scene`, frame `now` counted from 1, lacks, and
    /// composes its frame.
    fn build(&mut self, scene: &SceneDesc, now: u64) -> Result<(), String> {
        let mut lacking = Vec::new();
        self.fills = 0;
        for instance in &scene.frame.instances {
            let at = instance.fill.0 as usize;
            if self.used[at] != now {
                self.used[at] = now;
                self.fills += 1;
                if self.rasters[at].is_none() {
                    lacking.push(instance.fill);
                }
            }
        }
        self.made = lacking.len() as u64;
        if !lacking.is_empty() {
            let mut prepared = Vec::with_capacity(lacking.len());
            for id in &lacking {
                let fill = scene.fills.get(id).ok_or("an instance without its fill")?;
                prepared.push(spinext_core::prepare(fill).map_err(|e| format!("prepare: {e:?}"))?);
            }
            let made = self
                .r
                .rasterize_all(&prepared)
                .map_err(|e| format!("rasterize: {e:?}"))?;
            for (id, raster) in lacking.iter().zip(made) {
                self.rasters[id.0 as usize] = Some(raster);
            }
        }
        self.frame.instances.clear();
        for instance in &scene.frame.instances {
            let raster = self.rasters[instance.fill.0 as usize];
            let raster = raster.ok_or("an instance without its raster")?;
            self.frame.instances.push(instance.with_raster(raster));
        }
        self.frame.groups.clone_from(&scene.frame.groups);
        Ok(())
    }

    /// Releases the rasters that frame `now`, counted from 1, does not use.
    fn release(&mut self, now: u64) -> Result<(), String> {
        for (raster, used) in self.rasters.iter_mut().zip(&self.used) {
            if *used == now {
                continue;
            }
            if let Some(id) = raster.take() {
                self.r.release(id).map_err(|e| format!("release: {e:?}"))?;
            }
        }
        Ok(())
    }

    /// The counts of the last frame, in [`NAMES`]' order.
    fn counts(&mut self) -> [u64; NAMES.len()] {
        let log = self.r.key_log();
        [
            self.frame.instances.len() as u64,
            self.frame.groups.len() as u64,
            self.fills,
            self.made,
            self.rasters.iter().flatten().count() as u64,
            log.candidates,
            self.r.keys_skipped(),
            log.passes.len() as u64,
        ]
    }
}

/// The counts of a checked frame: its instances and groups, the fills they
/// name, the rasters made for it and those held after it, and the
/// renderer's: key candidates, keys left out under opaque ones, key passes.
const NAMES: [&str; 8] = [
    "instances",
    "groups",
    "fills",
    "rasters_made",
    "rasters_held",
    "candidates",
    "keys_skipped",
    "key_passes",
];

/// `setup`: the last frame's token and what the renderer recorded since it
/// dropped, untimed. `frame`: the next frame, timed.
impl Frames for WindowFrames<'_> {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        self.r.take_render_times();
        self.r.take_flush_times();
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let scenes = self.scenes;
        let scene = &scenes[tri(self.next, STEPS) as usize];
        self.next += 1;
        let c0 = profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        self.build(scene, self.next)?;
        let prepare = t0.elapsed().as_secs_f64() * 1e6;
        let token = self
            .r
            .render_in_place(&self.frame, self.tile, &self.frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        token.wait();
        self.release(self.next)?;
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some(token);
        self.made_ever += self.made;

        let gpu = Gpu::take(&mut self.r, self.sampled)?;
        let mut rows: Vec<(String, f64)> = [
            ("frame_wall", wall),
            ("frame_cpu", c1.saturating_sub(c0) as f64 / 1e3),
            ("prepare_wall", prepare),
            ("gpu_flush", gpu.flush),
            ("gpu_frame", gpu.renders + gpu.flush),
        ]
        .map(|(k, v)| (k.to_string(), v))
        .into();
        rows.extend(gpu.stages);
        Ok(FrameOut {
            rows,
            gpu: gpu.span,
            traced: None,
        })
    }
}

/// The frames of `kind`, its distinct ones `scenes`, after the check of a
/// whole wave (`name` in errors) against `want`, `cpu`'s pixels of each
/// scene, and the block's items but `change`.
fn checked<'a>(
    name: &str,
    kind: Kind,
    scenes: &'a [SceneDesc],
    want: &[Vec<u8>],
    tile: TileSize,
    sampled: bool,
) -> Result<(WindowFrames<'a>, Vec<(String, String)>), String> {
    let fail = |e: String| format!("{name}: {e}");
    let mut w = WindowFrames::new(scenes, tile, sampled).map_err(fail)?;
    let mut counts = Vec::new();
    for f in 0..=2 * STEPS {
        let fail = |e: String| format!("{name}: frame {f}: {e}");
        w.setup().map_err(fail)?;
        w.frame().map_err(fail)?;
        let got = w.last.as_ref().map(InPlace::pixels).unwrap_or_default();
        let want = &want[tri(f, STEPS) as usize];
        check_equal(&format!("{name}: frame {f}"), &got, want)?;
        if f > 0 {
            made_in(kind, 1, w.made).map_err(fail)?;
        }
        counts.push(w.counts());
    }
    let mut items = pixels_item(&format!(
        "frames 0 to {}, every distinct one there and back, equal to cpu's",
        2 * STEPS
    ));
    items.push((
        "untimed".to_string(),
        "every window's text layout and the scenes' descriptions, made at set-up".to_string(),
    ));
    items.extend(count_items(NAMES, &counts));
    Ok((w, items))
}

/// The unit `windows:{unit}` on a surface of `size`: its kinds, and the
/// blocks of each, in the order [`ordered_blocks`] gives for the run's
/// rotation, each block after its check; then the block's `run_` items.
fn run(h: &mut Host<'_>, unit: &str, size: SurfaceSize) -> Result<(), String> {
    let (tile, rotation) = (h.tile(), h.params.rotation);
    for kind in ordered_blocks(Kind::ALL.into(), rotation) {
        let (scenes, change) = scenes(kind, size)?;
        let want: Result<Vec<_>, _> = scenes.iter().map(|s| cpu_bytes(s, tile)).collect();
        let want = want?;
        for timing in ordered_blocks(timings(h.params.bench_markers), rotation) {
            let name = windows_name(unit, kind, timing);
            let (mut w, mut items) = checked(&name, kind, &scenes, &want, tile, timing.sampled)?;
            items.insert(2, ("change".to_string(), change.clone()));
            let (first, before) = (w.next, w.made_ever);
            let (pace, samples) = timing.pace.plan(&h.params);
            let device = w.r.device().retain();
            h.block(name.clone(), pace, samples, &device, &mut w, items)?;
            let made = made_in(kind, w.next - first, w.made_ever - before)
                .map_err(|e| format!("{name}: {e}"))?;
            let done = h.blocks.last_mut().ok_or("no block after its run")?;
            done.items.extend(made);
        }
    }
    Ok(())
}

/// Runs the unit `windows:{unit}`.
pub(super) fn windows_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let size = windows_size(unit).ok_or_else(|| format!("no windows unit {unit}"))?;
    run(h, unit, size)
}

#[cfg(test)]
mod tests {
    //! The units, the scenes and the blocks. What draws runs only with
    //! `SPINEXT_REQUIRE_METAL=1`.

    use super::*;
    use crate::workloads::{Params, Unit, WINDOWS_UNITS};

    /// The units have the sizes of their names, and the blocks their names
    /// and order; markers add one block and change no other.
    ///
    /// Catches: 4K's width with another height; a sampled block under the
    /// name of one without markers, or without being asked for.
    #[test]
    fn the_units_and_blocks() {
        let sizes = WINDOWS_UNITS.map(|u| match u {
            Unit::Windows(name) => {
                let size = windows_size(name).unwrap();
                assert_eq!(name, format!("{}x{}", size.width, size.height));
                (size.width, size.height)
            }
            other => panic!("{other:?}"),
        });
        assert_eq!(sizes, [(1280, 800), (3840, 2160)]);
        assert!(windows_size("2048x2048").is_none());

        let names = |markers| -> Vec<String> {
            let of = |kind| {
                let name = move |timing| windows_name("1280x800", kind, timing);
                timings(markers).into_iter().map(name)
            };
            Kind::ALL.into_iter().flat_map(of).collect()
        };
        let plain = [
            "windows/1280x800/window moved; metal in place; b2b warm",
            "windows/1280x800/window moved; metal in place; paced 16.7 ms",
            "windows/1280x800/page scrolled; metal in place; b2b warm",
            "windows/1280x800/page scrolled; metal in place; paced 16.7 ms",
        ];
        assert_eq!(names(false), plain);
        let with = names(true);
        assert_eq!(with.len(), 6);
        assert_eq!(
            with[2],
            "windows/1280x800/window moved; metal in place; b2b warm; sampled"
        );
        assert!(plain.iter().all(|name| with.iter().any(|n| n == name)));
    }

    /// At both sizes the damage is the whole surface, and each step leaves
    /// more than half of the instances as they are and not all; a move names
    /// the same fills.
    ///
    /// `scenes` itself fails where no row enters.
    ///
    /// Catches: a list that does not scroll at 4K; a window's shape that
    /// depends on its place; every page scrolled.
    #[test]
    fn the_scenes_change_as_named() {
        for unit in ["1280x800", "3840x2160"] {
            let size = windows_size(unit).unwrap();
            for kind in Kind::ALL {
                let (scenes, change) = scenes(kind, size).unwrap();
                println!("{unit} {kind:?}: {change}");
                assert_eq!(scenes.len() as u64, STEPS + 1);
                for pair in scenes.windows(2) {
                    let [a, b] = [&pair[0], &pair[1]];
                    assert_eq!(b.frame.damage, [Rect::of_surface(size)]);
                    let before: std::collections::HashSet<_> = a.frame.instances.iter().collect();
                    let same = b.frame.instances.iter().filter(|i| before.contains(i));
                    let (same, all) = (same.count(), b.frame.instances.len());
                    println!("{unit} {kind:?}: {same} of {all} instances as before");
                    assert!(same < all && 2 * same > all, "{unit} {kind:?}");
                    if kind == Kind::Moved {
                        assert!(b.fills.keys().eq(a.fills.keys()), "{unit}");
                    }
                }
            }
        }
    }

    /// The next row is one pixel below the window's edge at both units'
    /// window heights: rows 10 and 28 of 30.
    ///
    /// Catches: the title bar left out; a row that is on the edge, and so in
    /// the first frame already.
    #[test]
    fn the_list_starts_a_pixel_before_a_row() {
        for (height, first, row) in [(576, 11, 10), (1555, 40, 28)] {
            assert_eq!(first_scroll(height), first);
            assert_eq!(row * ROW - first, height - TITLE + 1);
        }
    }

    /// A raster made after the first frame is an error for `window moved`
    /// and counted for `page scrolled`.
    ///
    /// Catches: the count recorded and never compared.
    #[test]
    fn a_moved_window_makes_no_raster() {
        assert!(made_in(Kind::Moved, 9, 1).is_err());
        let zero = made_in(Kind::Moved, 9, 0).unwrap();
        assert_eq!(zero[1], ("run_rasters_made".into(), "0".into()));
        let some = made_in(Kind::Scrolled, 9, 3).unwrap();
        assert_eq!(some[0], ("run_frames".into(), "9".into()));
        assert_eq!(some[1], ("run_rasters_made".into(), "3".into()));
    }

    /// Of two renders the first is a fragment's and the last the frame's
    /// own: both are in the sum, the first alone in `fragments`, the last
    /// one's marks alone in the stages. Of one, there is no fragment.
    ///
    /// Catches: the stages of the fragment's render; the frame's own render
    /// among the fragments; a frame with a fragment refused.
    #[test]
    fn a_fragment_is_told_from_the_frame() {
        // Stage i lies between marker i and the next: `us` microseconds.
        let render = |start: f64, seconds: f64, us: u64| RenderTimes {
            gpu_seconds: seconds,
            gpu_start: start,
            gpu_end: start + seconds,
            in_place: true,
            keys: 1,
            marks: Some(std::array::from_fn(|i| {
                [Some((1 + i as u64) * us * 1000); 2]
            })),
        };
        let (fragment, own) = (render(1.0, 0.25, 7), render(2.0, 0.5, 11));
        let gpu = Gpu::of(&[fragment, own.clone()], 3.0, true).unwrap();
        assert_eq!(
            (gpu.renders, gpu.fragments, gpu.flush),
            (750_000.0, 250_000.0, 3.0)
        );
        assert_eq!(gpu.span, Some((1.0, 2.5)));
        let stage = |name: &str| gpu.stages.iter().find(|(k, _)| k == name).unwrap().1;
        for name in ["place", "sort", "segment", "composite"] {
            assert_eq!(stage(name), 11.0, "{name}");
        }
        assert_eq!(stage("gpu_cb"), 500_000.0);

        let gpu = Gpu::of(&[own], 0.0, false).unwrap();
        assert_eq!((gpu.renders, gpu.fragments), (500_000.0, 0.0));
        assert!(gpu.stages.is_empty());
        assert!(Gpu::of(&[], 0.0, false).is_err());
    }

    /// The pixel check of every kind at the units' own sizes, untimed.
    ///
    /// Catches: what only 4K has, as more than one key pass.
    #[test]
    #[ignore = "draws 10 frames on cpu at each size. SPINEXT_REQUIRE_METAL=1 cargo test --offline \
                --release -p spinext-timing --features app-blocks --lib real_sizes -- --ignored"]
    fn windows_at_their_real_sizes() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: windows_at_their_real_sizes: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        let tile = TileSize::T16;
        for unit in ["1280x800", "3840x2160"] {
            let size = windows_size(unit).unwrap();
            for kind in Kind::ALL {
                let (scenes, _) = scenes(kind, size).unwrap();
                let want: Vec<_> = scenes.iter().map(|s| cpu_bytes(s, tile).unwrap()).collect();
                let (_, items) = checked(unit, kind, &scenes, &want, tile, false).unwrap();
                println!("{unit} {kind:?}: {items:?}");
            }
        }
    }

    /// The blocks go through the host, at a small surface, markers asked
    /// for: their names, rows, frames, periods and items. Frame 0 makes
    /// every raster it uses, and a window moved by whole pixels makes none
    /// later.
    ///
    /// Catches: a row left out; stages in a block without markers; rasters
    /// made again at each frame.
    #[test]
    fn the_blocks_through_the_host() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: the_blocks_through_the_host: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        let params = Params {
            b2b_samples: 2,
            paced_frames: 3,
            paced_warmup: 2,
            bench_markers: true,
            ..Params::default()
        };
        let mut h = Host::for_tests(params).unwrap();
        run(&mut h, "test", SurfaceSize::new(640, 400)).unwrap();
        assert_eq!(h.blocks.len(), 6);
        let base = [
            "frame_wall",
            "frame_cpu",
            "prepare_wall",
            "gpu_flush",
            "gpu_frame",
        ];
        for (i, b) in h.blocks.iter().enumerate() {
            let timing = timings(true)[i % 3];
            let kind = Kind::ALL[i / 3];
            assert_eq!(b.name, windows_name("test", kind, timing));
            assert_eq!(b.frames.len(), [2, 3, 2][i % 3]);
            for f in &b.frames {
                let rows: Vec<&str> = f.rows.iter().map(|(k, _)| k.as_str()).collect();
                assert_eq!(rows[..5], base, "{}", b.name);
                assert_eq!(rows.len(), if timing.sampled { 13 } else { 5 });
                assert_eq!(rows.contains(&"composite"), timing.sampled);
            }
            let item = |name: &str| {
                let found = b.items.iter().find(|(k, _)| k == name);
                found.map(|(_, v)| v.as_str())
            };
            let paced = timing.pace == GamePace::Paced16;
            assert_eq!(item("period_ns"), paced.then_some("16666667"));
            assert!(item("untimed").is_some() && item("change").is_some());
            for name in NAMES {
                let values = item(name).unwrap();
                println!("{}: {name} {values}", b.name);
                assert_eq!(values.split(',').count() as u64, 2 * STEPS + 1, "{name}");
            }
            // The warm-up's frames are among them.
            let frames: usize = item("run_frames").unwrap().parse().unwrap();
            assert!(frames >= b.frames.len() + 2, "{}: {frames}", b.name);
            assert!(item("run_rasters_made").is_some());
            if kind == Kind::Moved {
                let made = item("rasters_made").unwrap().split_once(',').unwrap();
                assert!(made.0 != "0" && made.1.split(',').all(|n| n == "0"));
            }
        }
    }
}
