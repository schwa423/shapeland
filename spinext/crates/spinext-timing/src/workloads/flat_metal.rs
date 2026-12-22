// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whole frames on `metal` with the second preparation (D-83 item 2):
//! the units `frame-flat-metal:{scene}` and its baseline
//! `frame-prepare-metal:{scene}` ([`super::FLAT_FRAME_METAL_UNITS`]), one
//! block each ([`super::frame_metal_block`]): `metal` rendering in place
//! at T16, back to back, warm.
//!
//! **The fills.** For Glyph, Line and Paragraph, those of the
//! `frame-flat` and `frame-prepare` blocks ([`super::flat_frame`]): every
//! fill of the scene at scale 1.0 or 1.1, alternating, by `place` and
//! `transform_flat` from paths flattened at setup at each fill's level
//! ([`place_all`]) or by `spinext_core::prepare` ([`prepare_all`]). For
//! Tiger and Paris-30k at 1280 × 800 (and at 2048 × 2048 in the group
//! `flat-frame-gpu`, [`super::FLAT_FRAME_GPU_UNITS`]), those of the `place:` and
//! `prepare-alt:` bench units ([`super::flat_bench`]): the fills the
//! demo's guarded builder prepares for zoom views A and B, alternating,
//! by [`place_view`] or [`prepare_view`] (the builder's batch checked at
//! load). Frames alternate from the first (scale 1.0, view A), warm-up
//! frames included.
//!
//! **The frame.** Its instances and group clips are fixed per scale or
//! view: for the text scenes the scene's frame (`to_frame`), for the
//! bench scenes the frame the builder builds for the view
//! ([`stage_frame`]). Each raster it names is recorded at setup as an
//! index into the frame's batch of prepared fills ([`Template`]); a timed
//! frame writes the ids `rasterize_all` returned into those places. Its
//! damage is the whole surface.
//!
//! A timed frame: (1) every fill prepared; (2) `rasterize_all`; (3) the
//! ids written into the frame and `render_in_place` of the whole
//! surface; (4) `wait()`; (5) the frame's rasters released. Rows,
//! microseconds: `frame_wall` (1 to 5), `frame_cpu` (the measuring
//! thread's CPU time over them), `prepare_wall`, `rasterize_wall`,
//! `render_wall`, `wait_wall`, `release_wall`, and `gpu_cb_plain` (the
//! command buffers' GPU time, as the `bench` blocks without markers give
//! it; it holds the flush of the fills queued by `rasterize_all`).
//!
//! Before timing, for each scale or view, the frame `metal` draws from
//! the block's fills must equal byte for byte the frame `simd` draws from
//! the same fills (R46); a difference stops the block. The pixels'
//! SHA-256 is the item `pixels_sha256_{s}`. After the block the last
//! timed frame's pixels must hash as its scale's or view's.

use std::time::Instant;

use objc2::Message;
use spinext_core::{
    Error, Fill, FlatPath, Frame, PreparedFill, Preparer, RasterId, Rect, Renderer, SurfaceSize,
    Target, TileSize,
};
use spinext_metal::renderer::testing::Hooks;
use spinext_metal::renderer::{InPlace, MetalRenderer};
use spinext_simd::SimdRenderer;
use spinext_testkit::scene::FillId;

use super::flat::{
    Fallbacks, SCALE_LABELS, flatten_all, level_of, place_all, prepare_all, scaled_fills, sha256,
};
use super::flat_bench::{
    BenchFills, VIEW_LABELS, ViewFills, common_items, flatten_paths, load, place_view,
    prepare_view, stage_frame,
};
use super::host::{FrameOut, Frames, Host, Pace};
use super::stages::{multiapp, plain_measures, with_damage};
use super::{
    FLAT_FRAMES, FRAME_METAL_PARIS_2048_FRAMES, FRAME_METAL_PARIS_FRAMES, frame_metal_block,
    is_flat_bench,
};

pub(super) mod chains;
pub(super) mod gpuflat;

/// The tile size of every block.
const TILE: TileSize = TileSize::T16;

/// A frame whose rasters are named by their fills' places in a batch.
#[derive(Clone, Debug)]
struct Template {
    frame: Frame,
    /// For each instance, its raster's index in the batch.
    slots: Vec<usize>,
    /// For each group with a clip, the group's index and its clip
    /// raster's index in the batch.
    clips: Vec<(usize, usize)>,
}

impl Template {
    /// The template of `frame`, whose rasters are named `base` to `base +
    /// n - 1` for the batch's fills 0 to n − 1; its damage made the whole
    /// surface. An error for a raster outside that range.
    fn new(mut frame: Frame, base: u32, n: usize) -> Result<Template, String> {
        let slot = |id: RasterId| -> Result<usize, String> {
            id.0.checked_sub(base)
                .map(|k| k as usize)
                .filter(|&k| k < n)
                .ok_or_else(|| format!("raster {} is not one of the batch's {n}", id.0))
        };
        let slots = frame
            .instances
            .iter()
            .map(|i| slot(i.raster))
            .collect::<Result<Vec<_>, _>>()?;
        let mut clips = Vec::new();
        for (g, grp) in frame.groups.iter().enumerate() {
            if let Some(c) = grp.clip {
                clips.push((g, slot(c.raster)?));
            }
        }
        frame.damage = vec![Rect::of_surface(frame.size)];
        Ok(Template {
            frame,
            slots,
            clips,
        })
    }

    /// The frame with the batch's rasters `ids` in place.
    fn bind(&mut self, ids: &[RasterId]) -> &Frame {
        for (inst, &k) in self.frame.instances.iter_mut().zip(&self.slots) {
            inst.raster = ids[k];
        }
        for &(g, k) in &self.clips {
            if let Some(c) = &mut self.frame.groups[g].clip {
                c.raster = ids[k];
            }
        }
        &self.frame
    }
}

/// Where a block's fills come from.
enum Source {
    /// A text scene's fills at each scale, and their flattened paths
    /// (`frame-flat-metal`) or none.
    Text {
        fills: [Vec<Fill>; 2],
        flats: Option<Vec<Result<FlatPath, Error>>>,
    },
    /// A bench scene's fills of each view, the flattened anchored paths
    /// (`frame-flat-metal`) or none, and the preparer `place_view` and
    /// `prepare_view` use.
    Bench {
        per_view: Box<[ViewFills; 2]>,
        flats: Option<Vec<Result<FlatPath, Error>>>,
        preparer: Preparer,
    },
}

impl Source {
    /// The prepared fills of scale or view `i`, with the fills that took
    /// the first preparation.
    fn outputs(&mut self, i: usize) -> Result<(Vec<PreparedFill>, Fallbacks), String> {
        match self {
            Source::Text {
                fills,
                flats: Some(flats),
            } => place_all(&fills[i], flats),
            Source::Text { fills, flats: None } => {
                Ok((prepare_all(&fills[i])?, Fallbacks::default()))
            }
            Source::Bench {
                per_view,
                flats: Some(flats),
                preparer,
            } => place_view(&per_view[i], flats, preparer),
            Source::Bench {
                per_view,
                flats: None,
                preparer,
            } => Ok((prepare_view(&per_view[i], preparer)?, Fallbacks::default())),
        }
    }
}

/// A block's state between frames.
struct MetalFrames {
    r: MetalRenderer,
    source: Source,
    templates: [Template; 2],
    /// Frames run so far, warm-up included; frame n is of index n % 2.
    frames: usize,
    /// The last frame's index, prepared fills and render, dropped in the
    /// next frame's setup.
    last: Option<(usize, Vec<PreparedFill>, InPlace)>,
    /// The ids of the rasters the last frame made and released.
    released: Vec<RasterId>,
}

impl MetalFrames {
    /// One frame of `list` at index `i`, untimed: rasterized, rendered in
    /// place, waited for, the rasters released; the pixels.
    fn draw(&mut self, i: usize, list: &[PreparedFill]) -> Result<Vec<u8>, String> {
        let ids = self.r.rasterize_all(list).map_err(|e| format!("{e:?}"))?;
        let frame = self.templates[i].bind(&ids);
        let token = self
            .r
            .render_in_place(frame, TILE, &frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        let pixels = token.pixels();
        drop(token);
        for id in ids {
            self.r.release(id).map_err(|e| format!("{e:?}"))?;
        }
        self.r.take_render_times();
        Ok(pixels)
    }
}

impl Frames for MetalFrames {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let i = self.frames % 2;
        self.frames += 1;
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let (list, _) = self.source.outputs(i)?;
        let t1 = Instant::now();
        let ids = self.r.rasterize_all(&list).map_err(|e| format!("{e:?}"))?;
        let t2 = Instant::now();
        let frame = self.templates[i].bind(&ids);
        let token = self
            .r
            .render_in_place(frame, TILE, &frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        let t3 = Instant::now();
        token.wait();
        let t4 = Instant::now();
        for &id in &ids {
            self.r.release(id).map_err(|e| format!("{e:?}"))?;
        }
        let t5 = Instant::now();
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some((i, list, token));
        self.released = ids;
        let us = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e6;
        let mut out = plain_measures(&mut self.r);
        let gpu = std::mem::take(&mut out.rows);
        out.rows = vec![
            ("frame_wall".to_string(), wall),
            ("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3),
            ("prepare_wall".to_string(), us(t0, t1)),
            ("rasterize_wall".to_string(), us(t1, t2)),
            ("render_wall".to_string(), us(t2, t3)),
            ("wait_wall".to_string(), us(t3, t4)),
            ("release_wall".to_string(), us(t4, t5)),
        ];
        out.rows.extend(gpu);
        Ok(out)
    }
}

/// A block's items, as `Host::block` takes them.
type Items = Vec<(String, String)>;

/// The labels of a scene's two frames in item names.
fn labels(scene: &str) -> [&'static str; 2] {
    if is_flat_bench(scene) {
        VIEW_LABELS
    } else {
        SCALE_LABELS
    }
}

/// Timed frames of `scene`'s blocks.
fn frames_of(scene: &str) -> usize {
    if scene == "paris-2048x2048" {
        FRAME_METAL_PARIS_2048_FRAMES
    } else if scene.starts_with("paris") {
        FRAME_METAL_PARIS_FRAMES
    } else {
        FLAT_FRAMES
    }
}

/// Stored segments of the flattened paths `flats`.
fn stored(flats: &[Result<FlatPath, Error>]) -> usize {
    flats
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .map(FlatPath::segment_count)
        .sum()
}

/// A text scene's source, templates and first items on a surface of
/// `size`.
fn text_source(
    scene: &str,
    size: SurfaceSize,
    flattened: bool,
) -> Result<(Source, [Template; 2], Items), String> {
    let desc = multiapp(scene, size)?;
    let whole = with_damage(&desc, vec![Rect::of_surface(size)]);
    let base: Vec<std::sync::Arc<Fill>> = desc.fills.values().cloned().collect();
    let map = desc
        .fills
        .keys()
        .enumerate()
        .map(|(k, &id): (usize, &FillId)| (id, RasterId(k as u32)))
        .collect();
    let frame = whole
        .to_frame(&map)
        .map_err(|f| format!("no raster for {f:?}"))?;
    let template = Template::new(frame, 0, base.len())?;
    let mut items = vec![
        (
            "note".to_string(),
            "scales 1.0 and 1.1 alternating; the fills of frame-flat and frame-prepare".to_string(),
        ),
        ("fills".to_string(), base.len().to_string()),
    ];
    let flats = flattened.then(|| {
        let levels: Vec<f64> = base.iter().map(|f| level_of(f)).collect();
        flatten_all(&base, &levels)
    });
    if let Some(f) = &flats {
        items.push(("stored_segments".to_string(), stored(f).to_string()));
    }
    let source = Source::Text {
        fills: scaled_fills(&base),
        flats,
    };
    Ok((source, [template.clone(), template], items))
}

/// A bench scene's source, templates and first items from its fills `b`.
fn bench_source(
    b: BenchFills,
    frames: usize,
    flattened: bool,
) -> Result<(Source, [Template; 2], Items, SurfaceSize), String> {
    let mut items = common_items(&b, frames);
    items.retain(|(k, _)| k != "timed_frames");
    let mut templates = Vec::new();
    for (i, label) in VIEW_LABELS.iter().enumerate() {
        let (frame, n) = stage_frame(&b.scene, &b.views[i], b.size)?;
        if n != b.per_view[i].fill_count() {
            return Err(format!(
                "view {label}: the builder's batch has {n} fills, the view {}",
                b.per_view[i].fill_count()
            ));
        }
        templates.push(Template::new(frame, 1, n)?);
    }
    let flats = flattened.then(|| flatten_paths(&b.paths, b.level));
    if let Some(f) = &flats {
        items.push(("stored_segments".to_string(), stored(f).to_string()));
    }
    let source = Source::Bench {
        per_view: Box::new(b.per_view),
        flats,
        preparer: Preparer::new(),
    };
    let templates: [Template; 2] = templates.try_into().expect("two views");
    Ok((source, templates, items, b.size))
}

/// The untimed results of `scene`'s block (`flattened`: the
/// `frame-flat-metal` block): its state, its items and the pixels' hash
/// of each scale or view. `size` is the text scenes' surface.
fn frame_metal_setup(
    scene: &str,
    size: SurfaceSize,
    flattened: bool,
) -> Result<(MetalFrames, Items, [String; 2]), String> {
    let frames = frames_of(scene);
    let (source, templates, mut items, size) = if is_flat_bench(scene) {
        let (s, t, i, sz) = bench_source(load(scene)?, frames, flattened)?;
        (s, t, i, sz)
    } else {
        let (s, t, i) = text_source(scene, size, flattened)?;
        (s, t, i, size)
    };
    items.insert(
        0,
        (
            "pixels".to_string(),
            "equal to simd from the same fills, at both scales or views".to_string(),
        ),
    );
    items.push(("timed_frames".to_string(), frames.to_string()));
    let mut r = MetalRenderer::new().ok_or("no Metal device")?;
    // design/019 section 7: no early flush in these groups' units, so that
    // both sides of a chains pair rasterize as one flush in the frame.
    r.set_early(false);
    r.set_probe(false)?;
    let mut w = MetalFrames {
        r,
        source,
        templates,
        frames: 0,
        last: None,
        released: Vec::new(),
    };
    let mut hashes = [String::new(), String::new()];
    let mut late = Vec::new();
    for (i, label) in labels(scene).iter().enumerate() {
        let (list, fb) = w.source.outputs(i)?;
        let segments: usize = list.iter().map(|f| f.segments.len()).sum();
        items.push((format!("output_segments_{label}"), segments.to_string()));
        if flattened {
            items.push((format!("refused_{label}"), fb.refused_item()));
            items.push((format!("errors_{label}"), fb.errors_item()));
        }
        let got = w.draw(i, &list)?;
        let want = simd_bytes(&w.templates[i], &list, size)?;
        if got != want {
            let n = got
                .chunks(4)
                .zip(want.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            return Err(format!("metal differs from simd at {label} at {n} pixels"));
        }
        hashes[i] = sha256(&got)?;
        late.push((format!("pixels_sha256_{label}"), hashes[i].clone()));
    }
    items.extend(late);
    Ok((w, items, hashes))
}

/// The frame of `template` drawn by `simd` from `list`, into a new target
/// of `size`; the rasters released.
fn simd_bytes(
    template: &Template,
    list: &[PreparedFill],
    size: SurfaceSize,
) -> Result<Vec<u8>, String> {
    let mut simd = SimdRenderer::new();
    let ids = simd
        .rasterize_all(list)
        .map_err(|e| format!("simd: {e:?}"))?;
    let mut t = template.clone();
    let mut target = Target::new(size);
    simd.render(t.bind(&ids), TILE, &mut target)
        .map_err(|e| format!("simd: {e:?}"))?;
    for id in ids {
        simd.release(id).map_err(|e| format!("simd: {e:?}"))?;
    }
    Ok(target.into_bytes())
}

/// The unit `frame-flat-metal:{scene}` (`flattened`) or
/// `frame-prepare-metal:{scene}`: its block, as the module says, back to
/// back, probes before and after the block only.
pub(super) fn frame_metal_part(
    h: &mut Host<'_>,
    scene: &str,
    flattened: bool,
) -> Result<(), String> {
    let block = frame_metal_block(scene, flattened);
    let (mut w, items, hashes) =
        frame_metal_setup(scene, h.size(), flattened).map_err(|e| format!("{block}: {e}"))?;
    let device = w.r.device().retain();
    let frames = frames_of(scene);
    h.block(block.clone(), Pace::B2b, frames, &device, &mut w, items)?;
    let (i, _, token) = w
        .last
        .take()
        .ok_or_else(|| format!("{block}: no timed frame"))?;
    let again = sha256(&token.pixels()).map_err(|e| format!("{block}: {e}"))?;
    if again != hashes[i] {
        return Err(format!(
            "{block}: the last timed frame's pixels at {} hash to {again}, the setup frame's to {}",
            labels(scene)[i],
            hashes[i]
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Mutations, run and restored (D-19): listed on each test.

    use spinext_core::{Color, Group, GroupClip, Instance};

    use super::*;
    use crate::demo::scenes::{BenchScene, Home, TIGER};
    use crate::workloads::bench::BenchKind;
    use crate::workloads::bench_blocks::bench_scene;
    use crate::workloads::flat_bench::with_views;

    const SIZE: SurfaceSize = SurfaceSize::new(1280, 800);

    fn item<'a>(items: &'a [(String, String)], k: &str) -> &'a str {
        &items
            .iter()
            .find(|(n, _)| n == k)
            .unwrap_or_else(|| panic!("no item {k}"))
            .1
    }

    fn gpu(test: &str) -> bool {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
            return false;
        }
        true
    }

    /// A template records each instance's and group clip's raster as its
    /// place in the batch, binds a batch's ids into those places, makes
    /// the damage the whole surface, and refuses a raster outside the
    /// batch.
    /// Mutation run: `Template::bind` without its loop over the clips:
    /// the clip kept the template's raster and the test failed; restored.
    #[test]
    fn a_template_binds_instances_and_clips() {
        let size = SurfaceSize::new(64, 32);
        let mut frame = Frame::new(size, Color::new(0, 0, 0, 255));
        frame.damage = vec![Rect::new(0, 0, 8, 8)];
        let inst = |raster| Instance {
            raster: RasterId(raster),
            dx: 0,
            dy: 0,
            color: Color::new(255, 0, 0, 255),
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 0,
        };
        frame.instances = vec![inst(3), inst(1), inst(3)];
        frame.groups = vec![
            Group {
                parent: 0,
                opacity: 255,
                clip: None,
            },
            Group {
                parent: 0,
                opacity: 128,
                clip: Some(GroupClip {
                    raster: RasterId(2),
                    dx: 1,
                    dy: 2,
                }),
            },
        ];
        let mut t = Template::new(frame.clone(), 1, 3).unwrap();
        assert_eq!(t.slots, [2, 0, 2]);
        assert_eq!(t.clips, [(1, 1)]);
        let ids = [RasterId(70), RasterId(71), RasterId(72)];
        let bound = t.bind(&ids).clone();
        let rasters: Vec<u32> = bound.instances.iter().map(|i| i.raster.0).collect();
        assert_eq!(rasters, [72, 70, 72]);
        assert_eq!(bound.groups[1].clip.unwrap().raster, RasterId(71));
        assert_eq!(bound.groups[0].clip, None);
        assert_eq!(bound.damage, [Rect::of_surface(size)]);
        assert!(Template::new(frame.clone(), 1, 2).is_err());
        assert!(Template::new(frame, 2, 3).is_err());
    }

    /// `--blocks flat-frame-metal` selects the ten units, each also by
    /// name, none in the default set; their block names are distinct and
    /// name `metal in place T16`.
    /// Mutation run: `parse_run_args` without the `flat-frame-metal` arm:
    /// the argument was rejected and the test failed; restored.
    #[test]
    fn flat_frame_metal_group_selects_the_units() {
        use crate::run::parse_run_args;
        use crate::workloads::{FLAT_FRAME_METAL_UNITS, Unit};
        let args = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "flat-frame-metal"])).unwrap();
        assert_eq!(a.units, FLAT_FRAME_METAL_UNITS);
        let mut names = std::collections::HashSet::new();
        for u in FLAT_FRAME_METAL_UNITS {
            let a = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(a.units, [u]);
            let name = match u {
                Unit::FrameFlatMetal(s) => frame_metal_block(s, true),
                Unit::FramePrepareMetal(s) => frame_metal_block(s, false),
                _ => panic!("{u:?}"),
            };
            assert!(name.contains("/metal in place T16; "), "{name}");
            assert!(names.insert(name));
        }
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        assert!(
            !d.units
                .iter()
                .any(|u| matches!(u, Unit::FrameFlatMetal(_) | Unit::FramePrepareMetal(_)))
        );
    }

    /// Runs `n` frames of `w`, each after its setup, and checks that each
    /// frame's pixels hash as its index's setup frame's and that the
    /// renderer holds none of the frame's rasters; returns the indices
    /// and the first frame's row names.
    fn run_frames(
        w: &mut MetalFrames,
        hashes: &[String; 2],
        n: usize,
    ) -> (Vec<usize>, Vec<String>) {
        let mut seen = Vec::new();
        let mut rows = Vec::new();
        for k in 0..n {
            w.setup().unwrap();
            let out = w.frame().unwrap();
            if k == 0 {
                rows = out.rows.iter().map(|(r, _)| r.clone()).collect();
            }
            let (i, _, token) = w.last.as_ref().unwrap();
            assert_eq!(sha256(&token.pixels()).unwrap(), hashes[*i]);
            seen.push(*i);
            assert!(!w.released.is_empty());
            for &id in &w.released {
                assert!(matches!(
                    w.r.raster_value(id),
                    Err(Error::UnknownRaster { .. })
                ));
            }
        }
        (seen, rows)
    }

    const ROWS: [&str; 8] = [
        "frame_wall",
        "frame_cpu",
        "prepare_wall",
        "rasterize_wall",
        "render_wall",
        "wait_wall",
        "release_wall",
        "gpu_cb_plain",
    ];

    /// On the GPU (only with `SPINEXT_REQUIRE_METAL=1`): for Glyph with
    /// both preparations, the setup's `metal` frames equal `simd`'s (or
    /// the setup fails), two setups give the same items and hashes, the
    /// frames alternate scales from 1.0, each timed frame's pixels hash
    /// as its scale's setup frame's and leave no raster held, and the
    /// rows are the module's. No fill is refused or fails.
    /// Mutation run: `MetalFrames::frame` taking its index as
    /// `self.frames / 2 % 2`: the second frame was at scale 1.0 and the
    /// test failed; restored.
    #[test]
    fn text_frames_alternate_and_match_simd() {
        if !gpu("text_frames_alternate_and_match_simd") {
            return;
        }
        for flattened in [true, false] {
            let (mut w, ia, ha) = frame_metal_setup("glyph", SIZE, flattened).unwrap();
            let (_, ib, hb) = frame_metal_setup("glyph", SIZE, flattened).unwrap();
            assert_eq!((&ia, &ha), (&ib, &hb));
            assert_ne!(ha[0], ha[1]);
            // Every fill is placed by some instance or group clip.
            let used: std::collections::BTreeSet<usize> = w.templates[0]
                .slots
                .iter()
                .copied()
                .chain(w.templates[0].clips.iter().map(|&(_, k)| k))
                .collect();
            assert_eq!(item(&ia, "fills"), used.len().to_string());
            assert_eq!(item(&ia, "timed_frames"), FLAT_FRAMES.to_string());
            if flattened {
                assert!(item(&ia, "stored_segments").parse::<usize>().unwrap() > 0);
                for label in SCALE_LABELS {
                    assert_eq!(
                        item(&ia, &format!("refused_{label}")),
                        "level 0, range 0, origin 0, matrix 0, rows 0, budget 0"
                    );
                    assert_eq!(item(&ia, &format!("errors_{label}")), "none");
                }
            }
            let (seen, rows) = run_frames(&mut w, &ha, 4);
            assert_eq!(seen, [0, 1, 0, 1]);
            assert_eq!(rows, ROWS);
        }
    }

    /// On the GPU (only with `SPINEXT_REQUIRE_METAL=1`): a bench-shaped
    /// scene written for the test (a stroke, an opacity group, a clip
    /// path), zoom views A and B, with both preparations: the setup's
    /// `metal` frames equal `simd`'s, the items count the builder's fills
    /// per view, the frames alternate from view A and each hashes as its
    /// view's setup frame.
    /// Mutation run: `bench_source` naming the templates' rasters from 0
    /// (`Template::new(frame, 0, n)`): the last raster was outside the
    /// batch, the setup failed and the test failed; restored.
    #[test]
    fn bench_frames_alternate_and_match_simd() {
        if !gpu("bench_frames_alternate_and_match_simd") {
            return;
        }
        const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <clipPath id="c"><rect x="10" y="40" width="30" height="30"/></clipPath>
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6"><circle cx="30" cy="55" r="18" fill="#20a040"/></g>
  <g clip-path="url(#c)"><circle cx="20" cy="50" r="12" fill="#a0a020"/></g>
</svg>"##;
        let dims = (320, 200);
        let scene = BenchScene {
            home: Home::SceneSize,
            ..TIGER
        };
        for flattened in [true, false] {
            let (demo, home) = bench_scene(&scene, SCENE, dims).unwrap();
            let b = with_views(demo, home, dims, BenchKind::Zoom, "test").unwrap();
            let fills = [b.per_view[0].fill_count(), b.per_view[1].fill_count()];
            let (source, templates, items, size) = bench_source(b, 9, flattened).unwrap();
            assert!(templates.iter().any(|t| !t.clips.is_empty()));
            assert_eq!(item(&items, "fills_A"), fills[0].to_string());
            assert_eq!(item(&items, "fills_B"), fills[1].to_string());
            let mut r = MetalRenderer::new().unwrap();
            r.set_probe(false).unwrap();
            let mut w = MetalFrames {
                r,
                source,
                templates,
                frames: 0,
                last: None,
                released: Vec::new(),
            };
            let mut hashes = [String::new(), String::new()];
            for (i, hash) in hashes.iter_mut().enumerate() {
                let (list, _) = w.source.outputs(i).unwrap();
                let got = w.draw(i, &list).unwrap();
                assert_eq!(got, simd_bytes(&w.templates[i], &list, size).unwrap());
                *hash = sha256(&got).unwrap();
            }
            assert_ne!(hashes[0], hashes[1]);
            let (seen, rows) = run_frames(&mut w, &hashes, 3);
            assert_eq!(seen, [0, 1, 0]);
            assert_eq!(rows, ROWS);
        }
    }
}
