// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `metal`'s paced full redraw with paths retained, rendered in place
//! (design/009, "The experiment"): each frame every raster is released
//! (setup, not timed), then `rasterize_all` of the prepared fills, the
//! frame, `render_in_place()` of the whole surface and its wait are the
//! timed region, as S4's timed region (the renderer's calls to GPU
//! completion). In the window the block is display-paced, and each frame's
//! target buffer is presented after the timed region. The back-to-back
//! whole-frame block renders the same frame with the same timed region
//! and rows, back to back, on both hosts, presenting nothing.

use std::collections::BTreeMap;
use std::time::Instant;

use objc2::Message;
use spinext_core::{PreparedFill, RasterId, Rect, Renderer};
use spinext_metal::metal::Buffer;
use spinext_metal::renderer::testing::Hooks;
use spinext_metal::renderer::{InPlace, MetalRenderer};
use spinext_testkit::scene::{FillId, SceneDesc};

use super::host::{FrameOut, Frames, Host, Pace};
use super::stages::{check_equal, cpu_bytes, gpu_span, metal, multiapp, prepared, with_damage};
use super::{B2B_FULL_FRAMES, B2B_FULL_PREFIX, PACED_FULL_PREFIX};

/// The paced full redraw's state between frames.
struct FullRedraw {
    r: MetalRenderer,
    whole: SceneDesc,
    ids: Vec<FillId>,
    list: Vec<PreparedFill>,
    rasters: BTreeMap<FillId, RasterId>,
    tile: spinext_core::TileSize,
    /// The last frame's render, complete, kept for the present.
    last: Option<InPlace>,
    /// `cpu`'s pixels of the frame.
    cpu: Vec<u8>,
}

impl FullRedraw {
    fn rasterize(&mut self) -> Result<(), String> {
        let ids = self
            .r
            .rasterize_all(&self.list)
            .map_err(|e| format!("{e:?}"))?;
        self.rasters = self.ids.iter().copied().zip(ids).collect();
        Ok(())
    }
}

impl Frames for FullRedraw {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        for (_, id) in std::mem::take(&mut self.rasters) {
            self.r.release(id).map_err(|e| format!("{e:?}"))?;
        }
        self.r.take_render_times();
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        self.rasterize()?;
        let frame = self
            .whole
            .to_frame(&self.rasters)
            .map_err(|f| format!("no raster for {f:?}"))?;
        let token = self
            .r
            .render_in_place(&frame, self.tile, &frame.damage)
            .map_err(|e| format!("{e:?}"))?;
        token.wait();
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some(token);
        let times = self.r.take_render_times();
        let gpu: f64 = times.iter().map(|t| t.gpu_seconds).sum();
        Ok(FrameOut {
            rows: vec![
                ("frame_wall".to_string(), wall),
                ("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3),
                ("gpu_cb".to_string(), gpu * 1e6),
            ],
            gpu: gpu_span(&times),
            traced: None,
        })
    }

    fn presentable(&self) -> Option<(&Buffer, &[u8])> {
        let token = self.last.as_ref()?;
        Some((self.r.in_place_buffer(token), &self.cpu))
    }
}

/// The paced full-redraw block of `scene` at the parameters' period (in
/// the window, display-paced and presented): its frame's pixels checked
/// against `cpu`'s first, then the warm-up and timed frames at the
/// cadence. Rows `frame_wall`, `frame_cpu` (the measuring thread's CPU
/// time over the timed region) and `gpu_cb` (the render's command
/// buffers' GPU time), microseconds; in the window also the present's
/// rows (`Host::display_paced`).
pub(super) fn paced_full(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    full_redraw(h, scene, false)
}

/// The back-to-back whole-frame block of `scene` (D-44): the paced full
/// redraw's frame, its timed region and rows, rendered with no pause
/// between frames after the b2b warm-up, [`B2B_FULL_FRAMES`] timed
/// frames, probes before and after the block only. On both hosts it runs
/// back to back and presents nothing.
pub(super) fn b2b_full(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    full_redraw(h, scene, true)
}

/// The full-redraw block of `scene`, paced as [`paced_full`] or back to
/// back as [`b2b_full`] when `b2b`.
fn full_redraw(h: &mut Host<'_>, scene: &str, b2b: bool) -> Result<(), String> {
    let (size, tile, p) = (h.size(), h.tile(), h.params);
    let block = if b2b {
        format!(
            "{B2B_FULL_PREFIX}{scene}/metal in place; full redraw, paths retained; back to back"
        )
    } else if h.windowed() {
        format!(
            "{PACED_FULL_PREFIX}{scene}/metal in place; full redraw, paths retained; display-paced"
        )
    } else {
        format!(
            "{PACED_FULL_PREFIX}{scene}/metal in place; full redraw, paths retained; {:.2}ms",
            p.period_ns as f64 / 1e6
        )
    };
    let desc = multiapp(scene, size)?;
    let whole = with_damage(&desc, vec![Rect::of_surface(size)]);
    let cpu = cpu_bytes(&whole, tile)?;
    let (ids, list) = prepared(&desc)?;
    let mut r = metal(&block)?;
    r.set_probe(false)?;
    let device = r.device().retain();
    let mut w = FullRedraw {
        r,
        whole,
        ids,
        list,
        rasters: BTreeMap::new(),
        tile,
        last: None,
        cpu,
    };
    // The pixel check: one frame of the block, in place.
    w.rasterize()?;
    {
        let frame = w
            .whole
            .to_frame(&w.rasters)
            .map_err(|f| format!("no raster for {f:?}"))?;
        let token =
            w.r.render_in_place(&frame, tile, &frame.damage)
                .map_err(|e| format!("{block}: {e:?}"))?;
        token.wait();
        check_equal(&block, &token.pixels(), &w.cpu)?;
    }
    let (pace, frames) = if b2b {
        (Pace::B2b, B2B_FULL_FRAMES)
    } else if h.windowed() {
        (
            Pace::Display {
                warmup: p.paced_warmup,
            },
            p.paced_frames,
        )
    } else {
        (
            Pace::Paced {
                period_ns: p.period_ns,
                warmup: p.paced_warmup,
            },
            p.paced_frames,
        )
    };
    h.block(
        block,
        pace,
        frames,
        &device,
        &mut w,
        vec![("pixels".to_string(), "equal to cpu".to_string())],
    )
}
