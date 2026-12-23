// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `game` units `meadow-1920x1080` and `meadow-3840x2160`: the drawn
//! side scroller ([`crate::meadow`]) beside the Tigers' scenes, `metal`
//! rendering in place, offscreen. Nothing of it stands for a cost model:
//! its counts are its art's.
//!
//! A frame places what moves, makes its rasters by one
//! `rasterize_placed_all`, renders the whole surface in place, waits, and
//! releases them; what stands still keeps the rasters made at set-up, its
//! instances moved by whole pixels. So there is one way to scroll, not
//! [`super::Policy`]'s four, and a unit has three blocks,
//! `game/meadow-WxH/drawn; metal in place; {b2b warm|paced 16.7 ms|paced
//! 8.33 ms}`, with [`super::GamePace`]'s periods. The meadow's second has
//! 120 frames whatever the pace.
//!
//! Rows: those of the other units. A shape is uploaded in the frame that
//! first draws it at a level, as an application would.
//!
//! **Before timing** the frames 0 and 1 must equal `simd`'s of the same
//! meadow byte for byte; the timed frames, warm-up included, go on from
//! frame 2. Items: `pixels`; [`Counts`]' fields by their names and the
//! renderer's `candidates` and `keys_skipped`, over the two frames, joined
//! by a comma; the host's.

use std::time::Instant;

use objc2::Message;
use spinext_core::{SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::Hooks;
use spinext_metal::renderer::{InPlace, MetalRenderer};
use spinext_simd::SimdRenderer;

use super::{GamePace, same_pixels};
use crate::meadow::play::{Counts, Player};
use crate::profile;
use crate::workloads::host::{FrameOut, Frames, Host};
use crate::workloads::ordered_blocks;
use crate::workloads::stages::{metal, pixels_item, plain_measures};

/// The surface of the unit `unit` (a name of [`crate::workloads::GAME_UNITS`]
/// after `game:`); `None` for a unit that is not a meadow's.
pub fn meadow_unit(unit: &str) -> Option<SurfaceSize> {
    match unit {
        "meadow-1920x1080" => Some(SurfaceSize::new(1920, 1080)),
        "meadow-3840x2160" => Some(SurfaceSize::new(3840, 2160)),
        _ => None,
    }
}

/// The blocks of a meadow's unit in the listed order: back to back, then
/// paced at 16.7 ms and at 8.33.
pub fn meadow_blocks() -> [GamePace; 3] {
    [GamePace::B2b, GamePace::Paced16, GamePace::Paced8]
}

/// The name of the block of the unit `unit` at `pace`.
pub fn meadow_name(unit: &str, pace: GamePace) -> String {
    format!("game/{unit}/drawn; metal in place; {}", pace.name())
}

/// A block's renderer, meadow and frame number.
pub struct MeadowFrames {
    r: MetalRenderer,
    player: Player,
    tile: TileSize,
    /// The next frame's number.
    next: u64,
    /// The last frame's render, dropped before the next.
    last: Option<InPlace>,
}

impl MeadowFrames {
    /// The state before frame 0 on a surface of `size`.
    pub fn new(size: SurfaceSize, tile: TileSize) -> Result<MeadowFrames, String> {
        let mut r = metal("game")?;
        r.set_probe(false)?;
        let player = Player::new(&mut r, size)?;
        // So that no frame's flush holds the stills'.
        r.flush();
        r.take_flush_times();
        Ok(MeadowFrames {
            r,
            player,
            tile,
            next: 0,
            last: None,
        })
    }

    /// The last frame's pixels, `Target::as_bytes`' layout; empty before
    /// the first.
    pub fn pixels(&self) -> Vec<u8> {
        self.last.as_ref().map(InPlace::pixels).unwrap_or_default()
    }
}

/// `setup`: the last frame's token and what the renderer recorded since it
/// dropped, untimed. `frame`: the next frame, timed.
impl Frames for MeadowFrames {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        self.r.take_render_times();
        self.r.take_flush_times();
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let f = self.next;
        self.next += 1;
        let c0 = profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let frame = self.player.build(&mut self.r, f)?;
        let prepare = t0.elapsed().as_secs_f64() * 1e6;
        let token = self
            .r
            .render_in_place(frame, self.tile, &frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        token.wait();
        self.player.release(&mut self.r)?;
        // The test aid's spin (`--busy-loop`), inside the timed region.
        crate::workloads::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some(token);

        let render = plain_measures(&mut self.r);
        let gpu_cb: f64 = render.rows.iter().map(|(_, v)| v).sum();
        let flushes = self.r.take_flush_times();
        let gpu_flush = flushes.iter().map(|e| e.gpu_end - e.gpu_start).sum::<f64>() * 1e6;
        Ok(FrameOut {
            rows: [
                ("frame_wall", wall),
                ("frame_cpu", c1.saturating_sub(c0) as f64 / 1e3),
                ("prepare_wall", prepare),
                ("gpu_flush", gpu_flush),
                ("gpu_frame", gpu_cb + gpu_flush),
            ]
            .map(|(k, v)| (k.to_string(), v))
            .into(),
            gpu: render.gpu,
            traced: None,
        })
    }
}

/// The meadow on `size` after its check (`name` in errors): its frames,
/// frame 2 next, and its items.
pub fn meadow_checked(
    name: &str,
    size: SurfaceSize,
    tile: TileSize,
) -> Result<(MeadowFrames, Vec<(String, String)>), String> {
    let fail = |e: String| format!("{name}: {e}");
    let mut w = MeadowFrames::new(size, tile).map_err(fail)?;
    let mut simd = SimdRenderer::new();
    let mut want = Player::new(&mut simd, size).map_err(fail)?;
    let mut counts: Vec<[u64; 11]> = Vec::new();
    for f in 0..2 {
        let fail = |e: String| format!("{name}: frame {f}: {e}");
        w.setup().map_err(fail)?;
        w.frame().map_err(fail)?;
        let mut target = Target::new(size);
        want.draw(&mut simd, f, tile, &mut target).map_err(fail)?;
        same_pixels(&w.pixels(), target.as_bytes(), "simd").map_err(fail)?;
        let candidates = w.r.key_log().candidates;
        counts.push(figures(w.player.counts(), candidates, w.r.keys_skipped()));
    }
    let mut items = pixels_item("frames 0 and 1 equal to simd's of the same meadow");
    items.extend(NAMES.iter().enumerate().map(|(i, name)| {
        let values: Vec<String> = counts.iter().map(|c| c[i].to_string()).collect();
        (name.to_string(), values.join(","))
    }));
    Ok((w, items))
}

/// The names of [`figures`].
const NAMES: [&str; 11] = [
    "paths",
    "instances",
    "groups",
    "clips",
    "rasters_made",
    "pieces_bound",
    "rasters_kept",
    "kept_pieces_bound",
    "tiles_covered",
    "candidates",
    "keys_skipped",
];

/// A frame's counts, in [`NAMES`]' order.
fn figures(c: Counts, candidates: u64, keys_skipped: u64) -> [u64; 11] {
    [
        c.paths,
        c.instances,
        c.groups,
        c.clips,
        c.rasters_made,
        c.pieces_bound,
        c.rasters_kept,
        c.kept_pieces_bound,
        c.tiles_covered,
        candidates,
        keys_skipped,
    ]
}

/// Runs the unit `unit`, a meadow on `size`: its blocks in the order
/// [`ordered_blocks`] gives for the run's rotation, each after its check.
pub(super) fn meadow_part(h: &mut Host<'_>, unit: &str, size: SurfaceSize) -> Result<(), String> {
    for pace in ordered_blocks(meadow_blocks().into(), h.params.rotation) {
        let name = meadow_name(unit, pace);
        let (host_pace, samples) = pace.plan(&h.params);
        let (mut w, items) = meadow_checked(&name, size, h.tile())?;
        let device = w.r.device().retain();
        h.block(name, host_pace, samples, &device, &mut w, items)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! The meadow's units and blocks. What draws runs only with
    //! `SPINEXT_REQUIRE_METAL=1`.

    use super::*;
    use crate::workloads::app_counts::ratio_pairs;
    use crate::workloads::{GAME_UNITS, Params, Unit};

    fn gpu(test: &str) -> bool {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
            return false;
        }
        true
    }

    /// The last two `game` units are the meadow's, of the size their names
    /// give; the others are not, and `game_unit` knows neither.
    /// Their blocks have names of their own, and no ratio of design/020
    /// reads them.
    ///
    /// Catches: 4K's width with 1080p's height; a meadow run as Tigers.
    #[test]
    fn the_units_and_blocks() {
        let sizes = GAME_UNITS.map(|u| match u {
            Unit::Game(name) => {
                let size = meadow_unit(name);
                assert!(size.is_none() || super::super::game_unit(name).is_none());
                size.map(|s| (s.width, s.height))
            }
            other => panic!("{other:?}"),
        });
        let want = [None, None, None, Some((1920, 1080)), Some((3840, 2160))];
        assert_eq!(sizes, want);
        let names = meadow_blocks().map(|pace| meadow_name("meadow-1920x1080", pace));
        assert_eq!(
            names,
            [
                "game/meadow-1920x1080/drawn; metal in place; b2b warm",
                "game/meadow-1920x1080/drawn; metal in place; paced 16.7 ms",
                "game/meadow-1920x1080/drawn; metal in place; paced 8.33 ms",
            ]
        );
        let pairs = ratio_pairs();
        assert!(pairs.iter().all(|p| !p.num.contains("meadow")));
    }

    /// `metal` draws the units' meadows as `simd` does, byte for byte, at
    /// both sizes: frames 0 and 1 by [`meadow_checked`], then, at 1080p,
    /// frames at a leap, a landing and the lap's end. The items hold two
    /// values each, and the frames made rasters and left the stills' only.
    ///
    /// Catches: a raster released before its render; a still's raster lost;
    /// a group's clip moved apart from its marks.
    #[test]
    fn metal_draws_the_meadow_as_simd_does() {
        if !gpu("metal_draws_the_meadow_as_simd_does") {
            return;
        }
        for unit in ["meadow-3840x2160", "meadow-1920x1080"] {
            let size = meadow_unit(unit).unwrap();
            let (mut w, items) = meadow_checked(unit, size, TileSize::T16).unwrap();
            assert_eq!(items.len(), 1 + NAMES.len());
            for (k, v) in &items[1..] {
                println!("{unit}: {k} {v}");
                assert_eq!(v.split(',').count(), 2, "{k}: {v}");
            }
            if size.width > 1920 {
                continue;
            }
            let mut simd = SimdRenderer::new();
            let mut want = Player::new(&mut simd, size).unwrap();
            for f in [130, 203, 2239, 2240] {
                w.next = f;
                w.setup().unwrap();
                w.frame().unwrap();
                let mut target = Target::new(size);
                want.draw(&mut simd, f, TileSize::T16, &mut target).unwrap();
                same_pixels(&w.pixels(), target.as_bytes(), "simd").unwrap();
                assert_eq!(w.player.held(), want.held());
            }
        }
    }

    /// A paced block goes through the host: its own period, the rows of the
    /// other units, the items of its check.
    ///
    /// Catches: the parameters' period; a row left out.
    #[test]
    fn a_block_through_the_host() {
        if !gpu("a_block_through_the_host") {
            return;
        }
        let params = Params {
            b2b_samples: 2,
            paced_frames: 3,
            paced_warmup: 2,
            ..Params::default()
        };
        let mut h = Host::for_tests(params).unwrap();
        meadow_part(&mut h, "test", SurfaceSize::new(640, 360)).unwrap();
        let names: Vec<&str> = h.blocks.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, meadow_blocks().map(|pace| meadow_name("test", pace)));
        for (b, frames) in h.blocks.iter().zip([2, 3, 3]) {
            assert_eq!(b.frames.len(), frames);
            for f in &b.frames {
                let rows: Vec<&str> = f.rows.iter().map(|(k, _)| k.as_str()).collect();
                let want = [
                    "frame_wall",
                    "frame_cpu",
                    "prepare_wall",
                    "gpu_flush",
                    "gpu_frame",
                ];
                assert_eq!(rows, want);
            }
        }
        let period = |i: usize| {
            let item = h.blocks[i].items.iter().find(|(k, _)| k == "period_ns");
            item.map(|(_, v)| v.as_str())
        };
        assert_eq!((period(1), period(2)), (Some("16666667"), Some("8333333")));
    }
}
