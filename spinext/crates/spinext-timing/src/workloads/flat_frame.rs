// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whole frames with the second preparation (design/016, "What to
//! measure"): the units `frame-flat:{scene}` and its baseline
//! `frame-prepare:{scene}`, for Glyph, Line and Paragraph, each with one
//! block per renderer of [`FRAME_RENDERERS`]: `cpu`, `simd` at 1 thread
//! and `simd` at its default thread count. CPU only: the blocks do no GPU
//! work of their own (the host's calibration probes before and after
//! each block still run their kernel).
//!
//! A timed frame is one transform change, the whole frame at scale 1.0
//! or 1.1, alternating from frame to frame (warm-up frames included), as
//! the `place` blocks' frames ([`super::flat`]):
//!
//! 1. every fill of the scene prepared at the frame's scale: in
//!    `frame-flat:` by `place` and `transform_flat` from paths flattened
//!    at the block's setup at each fill's level for scale 1.1, t = (0,
//!    0), a refused or failed fill by `spinext_core::prepare` (as
//!    `place_all` does); in `frame-prepare:` every fill by
//!    `spinext_core::prepare`;
//! 2. the prepared fills rasterized on the block's renderer
//!    (`rasterize_all`);
//! 3. the scene's frame, its damage the whole surface, built from the
//!    rasters (`to_frame`) and rendered at the harness's size and tile
//!    into a target held for the block;
//! 4. the frame's rasters released.
//!
//! Rows, microseconds, all of the same frame: `frame_wall` (steps 1 to
//! 4), `frame_cpu` (the measuring thread's CPU time over them),
//! `prepare_wall`, `rasterize_wall`, `render_wall` and `release_wall`
//! (each step's wall time). The prepared fills of a frame are kept past
//! the frame's end and dropped in the next frame's setup, outside the
//! timed region.
//!
//! At setup, before timing, each scale's frame is rendered once on the
//! block's renderer and once on a fresh `cpu`, and the pixels must be
//! equal (R46); their SHA-256 is the block's `pixels_sha256_{s}` item.
//! `frame-flat:` also renders `cpu`'s frame of the fills prepared by
//! `prepare` and counts the pixels that differ (`pixels_differing_{s}`):
//! the two preparations give different segments, so their pictures are
//! not compared for equality. After the block the last timed frame's
//! pixels must hash as its scale's setup frame's.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use spinext_core::{
    Error, Fill, FlatPath, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_metal::metal::MTLCreateSystemDefaultDevice;
use spinext_simd::SimdRenderer;
use spinext_testkit::scene::{FillId, SceneDesc};

use super::flat::{
    Fallbacks, SCALE_LABELS, flatten_all, level_of, place_all, prepare_all, scaled_fills, sha256,
};
use super::host::{FrameOut, Frames, Host, Pace};
use super::stages::{multiapp, with_damage};
use super::{
    FLAT_FRAMES, FRAME_CPU_FRAMES, FRAME_RENDERERS, frame_flat_blocks, frame_prepare_blocks,
};

/// A block's renderer: the index of its entry in [`FRAME_RENDERERS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    Cpu,
    Simd1,
    SimdDefault,
}

/// A renderer a block times, as [`Frames::make_trace_buffers`] needs it.
trait Timed: Renderer {
    /// Makes its worker threads' trace buffers; nothing without workers.
    fn make_trace_buffers(&self) {}
}

impl Timed for CpuRenderer {}

impl Timed for SimdRenderer {
    fn make_trace_buffers(&self) {
        // The renderer's own method, not this one.
        SimdRenderer::make_trace_buffers(self);
    }
}

impl Engine {
    const ALL: [Engine; 3] = [Engine::Cpu, Engine::Simd1, Engine::SimdDefault];

    /// A new renderer of this kind and its worker threads.
    fn renderer(self) -> (Box<dyn Timed>, usize) {
        match self {
            Engine::Cpu => (Box::new(CpuRenderer::new()), 1),
            Engine::Simd1 => (Box::new(SimdRenderer::with_threads(1)), 1),
            Engine::SimdDefault => {
                let r = SimdRenderer::new();
                let n = r.threads();
                (Box::new(r), n)
            }
        }
    }

    /// Timed frames of a block on this renderer.
    fn frames(self) -> usize {
        match self {
            Engine::Cpu => FRAME_CPU_FRAMES,
            Engine::Simd1 | Engine::SimdDefault => FLAT_FRAMES,
        }
    }
}

/// The fills of a frame at the scale index `i`: by `place` and
/// `transform_flat` when `flats` is given, else by `prepare`; with the
/// fills that took the first preparation.
fn prepare_frame(
    fills: &[Vec<Fill>; 2],
    flats: Option<&[Result<FlatPath, Error>]>,
    i: usize,
) -> Result<(Vec<PreparedFill>, Fallbacks), String> {
    match flats {
        Some(flats) => place_all(&fills[i], flats),
        None => Ok((prepare_all(&fills[i])?, Fallbacks::default())),
    }
}

/// `whole`'s frame of `list` (one prepared fill per id of `ids`, in
/// order) on `r`, untimed: rasterized, rendered into a new target at
/// `tile`, the rasters released; the target's bytes.
fn render_bytes(
    r: &mut dyn Renderer,
    whole: &SceneDesc,
    ids: &[FillId],
    list: &[PreparedFill],
    tile: TileSize,
) -> Result<Vec<u8>, String> {
    let rasters = r.rasterize_all(list).map_err(|e| format!("{e:?}"))?;
    let map: BTreeMap<FillId, RasterId> = ids.iter().copied().zip(rasters.clone()).collect();
    let frame = whole
        .to_frame(&map)
        .map_err(|f| format!("no raster for {f:?}"))?;
    let mut target = Target::new(frame.size);
    r.render(&frame, tile, &mut target)
        .map_err(|e| format!("{e:?}"))?;
    for id in rasters {
        r.release(id).map_err(|e| format!("{e:?}"))?;
    }
    Ok(target.into_bytes())
}

/// The pixels (4 bytes each) at which `a` and `b` differ.
fn pixels_differing(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| p != q)
        .count()
}

/// A `frame-flat` or `frame-prepare` block's state between frames.
struct WholeFrames {
    r: Box<dyn Timed>,
    /// The scene's fills at each scale.
    fills: [Vec<Fill>; 2],
    /// The flattened paths (`frame-flat`), or none (`frame-prepare`).
    flats: Option<Vec<Result<FlatPath, Error>>>,
    /// The scene, its damage the whole surface.
    whole: SceneDesc,
    /// The scene's fill ids, in fill order.
    ids: Vec<FillId>,
    tile: TileSize,
    /// The target every timed frame renders into.
    target: Target,
    /// Frames run so far, warm-up included; frame n is at scale index
    /// n % 2.
    frames: usize,
    /// The last frame's scale index and prepared fills, dropped in the
    /// next frame's setup.
    last: Option<(usize, Vec<PreparedFill>)>,
    /// The ids of the rasters the last frame made and released.
    released: Vec<RasterId>,
}

impl Frames for WholeFrames {
    fn make_trace_buffers(&self) {
        self.r.make_trace_buffers();
    }

    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let i = self.frames % 2;
        self.frames += 1;
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let (list, _) = prepare_frame(&self.fills, self.flats.as_deref(), i)?;
        let t1 = Instant::now();
        let ids = self.r.rasterize_all(&list).map_err(|e| format!("{e:?}"))?;
        let t2 = Instant::now();
        {
            let map: BTreeMap<FillId, RasterId> =
                self.ids.iter().copied().zip(ids.iter().copied()).collect();
            let frame = self
                .whole
                .to_frame(&map)
                .map_err(|f| format!("no raster for {f:?}"))?;
            self.r
                .render(&frame, self.tile, &mut self.target)
                .map_err(|e| format!("{e:?}"))?;
        }
        let t3 = Instant::now();
        for &id in &ids {
            self.r.release(id).map_err(|e| format!("{e:?}"))?;
        }
        let t4 = Instant::now();
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some((i, list));
        self.released = ids;
        let us = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e6;
        Ok(FrameOut {
            rows: vec![
                ("frame_wall".to_string(), wall),
                ("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3),
                ("prepare_wall".to_string(), us(t0, t1)),
                ("rasterize_wall".to_string(), us(t1, t2)),
                ("render_wall".to_string(), us(t2, t3)),
                ("release_wall".to_string(), us(t3, t4)),
            ],
            gpu: None,
            traced: None,
        })
    }
}

/// A block's items, as `Host::block` takes them.
type Items = Vec<(String, String)>;

/// The untimed results of a `frame-flat` block (`flattened`) or a
/// `frame-prepare` block of `scene` on `engine`: its state, its items
/// and the pixels' hash at each scale.
fn frame_setup(
    scene: &str,
    size: SurfaceSize,
    tile: TileSize,
    engine: Engine,
    flattened: bool,
) -> Result<(WholeFrames, Items, [String; 2]), String> {
    let desc = multiapp(scene, size)?;
    let whole = with_damage(&desc, vec![Rect::of_surface(size)]);
    let ids: Vec<FillId> = desc.fills.keys().copied().collect();
    let base: Vec<Arc<Fill>> = desc.fills.values().cloned().collect();
    let fills = scaled_fills(&base);
    let flats = flattened.then(|| {
        let levels: Vec<f64> = base.iter().map(|f| level_of(f)).collect();
        flatten_all(&base, &levels)
    });
    let (mut r, threads) = engine.renderer();
    let mut items = vec![
        (
            "pixels".to_string(),
            "equal to cpu at both scales".to_string(),
        ),
        ("fills".to_string(), base.len().to_string()),
        ("timed_frames".to_string(), engine.frames().to_string()),
        ("threads".to_string(), threads.to_string()),
    ];
    let mut hashes = [String::new(), String::new()];
    let mut late = Vec::new();
    for (i, label) in SCALE_LABELS.iter().enumerate() {
        let (list, fb) = prepare_frame(&fills, flats.as_deref(), i)?;
        let segments: usize = list.iter().map(|f| f.segments.len()).sum();
        items.push((format!("output_segments_{label}"), segments.to_string()));
        if flattened {
            items.push((format!("refused_{label}"), fb.refused_item()));
            items.push((format!("errors_{label}"), fb.errors_item()));
        }
        let got = render_bytes(r.as_mut(), &whole, &ids, &list, tile)?;
        let cpu = render_bytes(&mut CpuRenderer::new(), &whole, &ids, &list, tile)?;
        if got != cpu {
            let at = got.iter().zip(&cpu).position(|(a, b)| a != b).unwrap_or(0);
            return Err(format!(
                "{} differs from cpu at scale {label}, pixel {}",
                FRAME_RENDERERS[engine as usize],
                at / 4
            ));
        }
        hashes[i] = sha256(&got)?;
        late.push((format!("pixels_sha256_{label}"), hashes[i].clone()));
        if flattened {
            let (alt, _) = prepare_frame(&fills, None, i)?;
            let other = render_bytes(&mut CpuRenderer::new(), &whole, &ids, &alt, tile)?;
            late.push((
                format!("pixels_differing_{label}"),
                pixels_differing(&cpu, &other).to_string(),
            ));
        }
    }
    items.extend(late);
    let w = WholeFrames {
        r,
        fills,
        flats,
        whole,
        ids,
        tile,
        target: Target::new(size),
        frames: 0,
        last: None,
        released: Vec::new(),
    };
    Ok((w, items, hashes))
}

/// The unit `frame-flat:{scene}` (`flattened`) or
/// `frame-prepare:{scene}`: its three blocks, [`frame_flat_blocks`] or
/// [`frame_prepare_blocks`], as the module says, each back to back,
/// probes before and after the block only.
pub(super) fn frame_part(h: &mut Host<'_>, scene: &str, flattened: bool) -> Result<(), String> {
    let names = if flattened {
        frame_flat_blocks(scene)
    } else {
        frame_prepare_blocks(scene)
    };
    for (engine, block) in Engine::ALL.into_iter().zip(names) {
        let (mut w, items, hashes) = frame_setup(scene, h.size(), h.tile(), engine, flattened)
            .map_err(|e| format!("{block}: {e}"))?;
        let device =
            MTLCreateSystemDefaultDevice().ok_or_else(|| format!("{block}: no Metal device"))?;
        h.block(
            block.clone(),
            Pace::B2b,
            engine.frames(),
            &device,
            &mut w,
            items,
        )?;
        let (i, _) = w
            .last
            .take()
            .ok_or_else(|| format!("{block}: no timed frame"))?;
        let again = sha256(w.target.as_bytes()).map_err(|e| format!("{block}: {e}"))?;
        if again != hashes[i] {
            return Err(format!(
                "{block}: the last timed frame's pixels at scale {} hash to {again}, the setup \
                 frame's to {}",
                SCALE_LABELS[i], hashes[i]
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workloads::flat::{SCALES, scaled};
    use spinext_core::{flatten, place, transform_flat};

    const SIZE: SurfaceSize = SurfaceSize::new(1280, 800);
    const TILE: TileSize = TileSize::T16;
    const SCENES: [&str; 3] = ["glyph", "line", "paragraph"];

    fn item<'a>(items: &'a [(String, String)], k: &str) -> &'a str {
        &items.iter().find(|(n, _)| n == k).unwrap().1
    }

    /// Runs one frame of `w` after its setup; returns the frame's scale
    /// index.
    fn one(w: &mut WholeFrames) -> usize {
        w.setup().unwrap();
        assert!(w.last.is_none());
        w.frame().unwrap();
        w.last.as_ref().unwrap().0
    }

    /// The frames alternate scales from the first, at 1.0 first, and each
    /// frame's pixels hash as its scale's setup frame's, the two scales'
    /// hashes differing; on every renderer, for both units.
    /// Mutation run: `WholeFrames::frame` taking `i` as `self.frames / 2
    /// % 2`: the third frame's scale was 1.1 and the test failed;
    /// restored.
    #[test]
    fn frames_alternate_scales() {
        for engine in Engine::ALL {
            for flattened in [true, false] {
                let (mut w, _, hashes) =
                    frame_setup("glyph", SIZE, TILE, engine, flattened).unwrap();
                assert_ne!(hashes[0], hashes[1]);
                let mut seen = Vec::new();
                for _ in 0..5 {
                    let i = one(&mut w);
                    assert_eq!(sha256(w.target.as_bytes()).unwrap(), hashes[i]);
                    seen.push(i);
                }
                assert_eq!(seen, [0, 1, 0, 1, 0], "{engine:?} {flattened}");
            }
        }
    }

    /// Both units' blocks on `simd` at its default thread count make their
    /// workers' trace buffers when the harness asks, before a frame.
    ///
    /// Fails for `make_trace_buffers` missing from [`WholeFrames`] or from
    /// `simd`'s [`Timed`].
    #[test]
    fn workers_have_their_trace_buffers_before_a_frame() {
        use crate::workloads::trace_buffers::assert_buffers_when_asked;
        const TEST: &str =
            "workloads::flat_frame::tests::workers_have_their_trace_buffers_before_a_frame";
        if !crate::trace::tests::alone(TEST) {
            return;
        }
        for flattened in [true, false] {
            let engine = Engine::SimdDefault;
            let (mut w, ..) = frame_setup("glyph", SIZE, TILE, engine, flattened).unwrap();
            assert_buffers_when_asked(&mut w, &format!("flattened: {flattened}"));
        }
    }

    /// Two setups of each block give the same items, pixel hashes
    /// included, and a timed frame's pixels hash as the setup frame's of
    /// its scale: every scene on `cpu` and `simd` at 1 thread, Glyph on
    /// `simd` at its default thread count. No fill is refused or fails.
    /// Mutation run: one byte of the target changed after `render`
    /// (`self.target.as_bytes_mut()[0] ^= 1`) in `WholeFrames::frame`: a
    /// timed frame's pixels hashed differently from the setup frame's and
    /// the test failed; restored.
    #[test]
    fn pixel_hashes_stable_across_two_runs() {
        for scene in SCENES {
            for engine in Engine::ALL {
                if engine == Engine::SimdDefault && scene != "glyph" {
                    continue;
                }
                for flattened in [true, false] {
                    let (mut a, ia, ha) =
                        frame_setup(scene, SIZE, TILE, engine, flattened).unwrap();
                    let (_, ib, hb) = frame_setup(scene, SIZE, TILE, engine, flattened).unwrap();
                    let at = format!("{scene} {engine:?} {flattened}");
                    assert_eq!((&ia, &ha), (&ib, &hb), "{at}");
                    if flattened {
                        for label in SCALE_LABELS {
                            assert_eq!(
                                item(&ia, &format!("refused_{label}")),
                                "level 0, range 0, origin 0, matrix 0, rows 0, budget 0"
                            );
                            assert_eq!(item(&ia, &format!("errors_{label}")), "none");
                        }
                    }
                    for _ in 0..2 {
                        let i = one(&mut a);
                        assert_eq!(sha256(a.target.as_bytes()).unwrap(), ha[i], "{at}");
                        assert_eq!(
                            item(&ia, &format!("pixels_sha256_{}", SCALE_LABELS[i])),
                            ha[i]
                        );
                    }
                }
            }
        }
    }

    /// A `frame-flat` frame's prepared fills equal `transform_flat` of
    /// `place` called directly on each fill's path flattened at its level,
    /// with the scaled transform and t = (0, 0), at both scales; the
    /// segment items count them.
    /// Mutation run: `frame_setup` flattening every fill at twice its
    /// level (`level_of(f) * 2.0`): the prepared fills differed and the
    /// test failed; restored.
    #[test]
    fn flat_fills_are_transform_flat_of_place() {
        for scene in SCENES {
            let (mut w, items, _) = frame_setup(scene, SIZE, TILE, Engine::Cpu, true).unwrap();
            let desc = multiapp(scene, SIZE).unwrap();
            for _ in 0..2 {
                let i = one(&mut w);
                let (_, out) = w.last.as_ref().unwrap();
                assert_eq!(out.len(), desc.fills.len());
                for (j, f) in desc.fills.values().enumerate() {
                    let flat = flatten(&f.path, f.rule, level_of(f)).unwrap();
                    let p = place(&flat, scaled(f.transform, SCALES[i]), [0.0, 0.0]).unwrap();
                    assert_eq!(out[j], transform_flat(&flat, &p), "{scene} {i} fill {j}");
                }
                let segments: usize = out.iter().map(|f| f.segments.len()).sum();
                assert_eq!(
                    item(&items, &format!("output_segments_{}", SCALE_LABELS[i])),
                    segments.to_string()
                );
            }
        }
    }

    /// After a frame the renderer holds no raster: every id it has issued
    /// (ids start at 0 and only increase, on `cpu` and `simd`), the setup
    /// frames' and the timed frames' alike, is unknown to it, and the last
    /// frame made one raster per fill.
    /// Mutation run: the release loop of `WholeFrames::frame` skipping
    /// the last id (`&ids[..ids.len() - 1]`): that id's raster was still
    /// held and the test failed; restored.
    #[test]
    fn rasters_released_after_each_frame() {
        for engine in Engine::ALL {
            for flattened in [true, false] {
                let (mut w, _, _) = frame_setup("glyph", SIZE, TILE, engine, flattened).unwrap();
                for _ in 0..3 {
                    one(&mut w);
                    assert_eq!(w.released.len(), w.ids.len());
                    let top = w.released.iter().map(|id| id.0).max().unwrap();
                    for k in 0..=top {
                        assert!(
                            matches!(
                                w.r.raster_value(RasterId(k)),
                                Err(Error::UnknownRaster { .. })
                            ),
                            "{engine:?} {flattened}: raster {k} still held"
                        );
                    }
                }
            }
        }
    }

    /// `frame-flat:` counts the pixels of `cpu`'s frame that differ
    /// between the two preparations, and `pixels_differing` counts whole
    /// pixels.
    /// Mutation run: `pixels_differing` counting bytes (`a.iter().zip(b)`):
    /// the by-hand count was 3, not 2, and the test failed; restored.
    #[test]
    fn differing_pixels_counted() {
        let a = [0u8, 0, 0, 0, 1, 2, 3, 4, 9, 9, 9, 9];
        let b = [0u8, 0, 0, 0, 1, 2, 0, 0, 9, 9, 9, 8];
        assert_eq!(pixels_differing(&a, &b), 2);
        let (_, items, _) = frame_setup("glyph", SIZE, TILE, Engine::Cpu, true).unwrap();
        for label in SCALE_LABELS {
            let n: usize = item(&items, &format!("pixels_differing_{label}"))
                .parse()
                .unwrap();
            assert!(n <= (SIZE.width * SIZE.height) as usize);
        }
    }

    /// `--blocks flat-frame` selects the six units, which are not in the
    /// default set, and each unit's name parses back to it.
    /// Mutation run: `parse_run_args` without the `flat-frame` arm: the
    /// argument was rejected and the test failed; restored.
    #[test]
    fn flat_frame_group_selects_the_units() {
        use crate::run::parse_run_args;
        use crate::workloads::{FLAT_FRAME_UNITS, Unit};
        let args = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "flat-frame"])).unwrap();
        assert_eq!(a.units, FLAT_FRAME_UNITS);
        for u in FLAT_FRAME_UNITS {
            let a = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(a.units, [u]);
        }
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        assert!(
            !d.units
                .iter()
                .any(|u| matches!(u, Unit::FrameFlat(_) | Unit::FramePrepare(_)))
        );
    }
}
