// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a frame costs in GPU objects, and the render that stays on the
//! GPU (design/007), as cases of the GPU harness (`harness`,
//! described in `gpu.rs`): in a child process under API and shader
//! validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - A steady retained frame (the same frame rendered again) creates no
//!   buffer, commits one command buffer, waits once and encodes four
//!   compute passes; rendered in place it waits for nothing.
//! - A frame after one added raster uploads the frame tables, the new
//!   fill's segments and batch tables (its queued rasterize) and a
//!   chain's fixed cost, the same for a small and a large fill and below
//!   any raster's bytes; after its release, only the frame tables. A
//!   steady frame uploads the same bytes whatever other rasters are held.
//! - `render_in_place` returns before its frame completes, and reads
//!   nothing back on a fresh renderer, its flush carried or not; a steady
//!   `render` waits once and reads back its copied pixels and one error
//!   word per pass; a steady render in place reads only the error word
//!   of the in-place render whose frame slot it reuses.
//! - A frame carrying a flush opens a constant number of compute passes
//!   for its flush (3, or 2 with no sorted bits) and 4 of its own,
//!   whatever the fill count; repeated full redraws create no buffer once
//!   every buffer is sized.
//! - In place: a new surface size remakes the target buffer zeroed; an
//!   empty damage argument renders nothing; the frame's own damage is
//!   validated.
//! - `render_in_place` followed by its wait leaves the pixels of
//!   `render` and of `cpu`, on the generated sequences and the multi-app
//!   scenes (plain and rounded) at each tile size, with each step's
//!   partial damage, both waited for one at a time and issued three at a
//!   time back to back.
//! - A full redraw of the Glyph scene (every raster released,
//!   `rasterize_all`, a whole-surface render) is one command buffer,
//!   waited for once through `render` and not at all through
//!   `render_in_place`, and its pixels equal
//!   `cpu`'s: as it comes, with the batch cut into several chains, with
//!   a pool growth, with a compaction; and so is each frame of
//!   rasterize, render, rasterize more, render again.
//!
//! Mutations checked: a frame table written into a new buffer each
//! render (`Persistent::write` dropping the buffer first) fails `steady`
//! on buffers created; `render_in_place` waiting for its own pass fails
//! `steady` on the in-place waits; `InPlace::pixels()` reading the
//! target buffer at once, without its own wait and without waiting for
//! the target's writers, fails `in_place/generated` on pixels (the
//! render still runs); composite left out of the pass fails
//! `in_place/generated` on pixels.
//! The flush committed in a command buffer of its own fails
//! `full_redraw` on command buffers (2); `render_in_place` waiting for
//! its render fails it on waits; the frame's passes committed before the
//! flush's chains fails it on pixels.
//! - `render` copies back exactly the damaged tiles: into a target
//!   pre-filled with a sentinel colour, on a surface whose size is not a
//!   multiple of the tile size, at each tile size, for damage sets that
//!   exercise the copy's spans (a single tile; a full tile row; the
//!   whole surface; two runs in one tile row, interior or spanning the
//!   row, separated by one undamaged tile; a run ending at the partial
//!   right-edge tile; the bottom partial tile row, alone and below full
//!   rows; a checkerboard), every pixel of a damaged tile equals `cpu`'s
//!   and every other pixel holds the sentinel.
//!
//! Mutations checked for `copy_back`: a run extended by one tile, a run
//! cut one tile short, and a tile row with one undamaged tile copied as
//! a whole-width row each fail it on pixels.
//!
//! Not caught: `free_slot` reusing a slot whose render still runs
//! without waiting for it, since on these scenes the older render has
//! finished by the time a third is encoded. An `InPlace` with `earlier`
//! empty: `pixels()` waits for every writer of the target buffer, and
//! `is_complete()` and `wait()` cannot tell it apart, since one queue
//! completes its command buffers in the order they were committed.

mod common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// The cost cases: a few renders of one multi-app scene.
const COST_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// The in-place plays: three renderers and `cpu` on every case at every
/// tile size, under shader validation.
const PLAY_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// A steady retained frame creates no buffer, and uses one command
/// buffer and one wait.
#[test]
fn steady() {
    run_in_child("frame_cost/steady", COST_TIMEOUT);
}

/// A frame after one added raster uploads the frame tables, the new
/// fill's segments, fill words, items and fill-table row, and a fixed
/// residual that is the same for the smallest, the median and the
/// largest fill and below any of their raster's bytes; no raster bytes.
///
/// Mutation checked: `write_tables()` adding each queued fill's rows × 4
/// to the bytes it reports uploaded (no write) fails this test (the
/// residuals differ by fill).
#[test]
fn added_raster() {
    run_in_child("frame_cost/added_raster", COST_TIMEOUT);
}

/// A steady frame uploads the same bytes after another scene's rasters
/// are made and held: per-raster data is not uploaded per frame.
///
/// Mutation checked: `issue()` adding one `RasterBound` per header slot
/// to the frame's bytes uploaded (a counter only) fails this test.
#[test]
fn upload_with_rasters_held() {
    run_in_child("frame_cost/upload_with_rasters_held", COST_TIMEOUT);
}

/// `render_in_place` returns before its frame completes: of five renders
/// on an idle queue at least one is not complete when it returns, and so
/// is a full redraw carrying the flush; each encodes the frame's four
/// compute passes.
///
/// Mutation checked: `render_in_place()` waiting for its own command
/// buffer through `crate::metal::wait` before returning fails this test
/// (every render complete on return).
#[test]
fn in_place_returns_early() {
    run_in_child("frame_cost/in_place_returns_early", COST_TIMEOUT);
}

/// Repeated full redraws (every raster released, `rasterize_all`, a
/// whole-surface render), through `render` and in place: once the first
/// compaction has made its spare set, a cycle creates no buffer and
/// grows no pool, and every cycle is one command buffer with `cpu`'s
/// pixels.
///
/// Mutation checked: `encode_compact()` making a new spare entry buffer
/// on every compaction (counted) fails this test (1 buffer created in
/// cycle 3).
#[test]
fn repeated_full_redraw() {
    run_in_child("frame_cost/repeated_full_redraw", COST_TIMEOUT);
}

/// A flush carried by a frame opens the same compute passes for 1, 40
/// and every fill of the Glyph scene: 3 when its sort has sorted bits,
/// 2 when it has none; the frame's own passes stay 4.
///
/// Mutation checked: `encode_emit()` opening and ending one extra
/// compute encoder, with no dispatch, per 32 fills of the chain fails
/// this test (4 passes for 1 fill).
#[test]
fn flush_passes() {
    run_in_child("frame_cost/flush_passes", COST_TIMEOUT);
}

/// A render in place at a new surface size uses a target buffer made
/// zeroed at that size: the token's size is the new one, and its pixels
/// are `cpu`'s in the damaged tile and zero elsewhere.
///
/// Mutation checked: `target_buffer()` keeping the old buffer when the
/// new size's pixels fit in it fails this test (stale bytes outside the
/// damaged tile).
#[test]
fn size_change_remakes_the_target() {
    run_in_child("frame_cost/size_change", COST_TIMEOUT);
}

/// A render in place with an empty damage argument commits nothing,
/// encodes no pass, is complete at once and leaves the previous pixels,
/// though the frame's own damage covers a changed background.
///
/// Mutation checked: `render_in_place()` rendering the frame's own
/// damage when the argument is empty fails this test (1 command buffer).
#[test]
fn empty_damage_renders_nothing() {
    run_in_child("frame_cost/empty_damage", COST_TIMEOUT);
}

/// `render_in_place` validates the frame's own damage as `render` does,
/// whatever its damage argument.
///
/// Mutation checked: `render_in_place()` validating a copy of the frame
/// whose damage is the argument fails this test (`Ok`).
#[test]
fn frame_damage_is_validated() {
    run_in_child("frame_cost/frame_damage_validated", COST_TIMEOUT);
}

/// What a render reads back and the waits it makes, as `FrameLog`
/// documents them: a steady `render` waits once and reads its copied
/// pixels and one error word per pass; an in-place render on a fresh
/// renderer, with its flush apart or carried, reads nothing and waits
/// for nothing; a steady in-place render that reuses a frame slot an
/// unread in-place render left reads that render's error word and makes
/// one wait, which does not block when every earlier token was waited
/// for.
///
/// Mutations checked: `render_in_place()` reading its pass's error word
/// before returning fails this test on bytes read back (4 on a fresh
/// renderer); `render()` waiting for its own command buffer a second
/// time before the copy fails it on waits made (2);
/// `render_in_place()` calling `crate::metal::count_read(4)` after
/// `render_stages()` returns (accounting only) fails it on bytes read
/// back (8 for a steady render in place).
#[test]
fn read_back_and_waits() {
    run_in_child("frame_cost/read_back_and_waits", COST_TIMEOUT);
}

/// A full redraw of the Glyph scene, through `render` and
/// `render_in_place`, is one command buffer with its flush.
#[test]
fn full_redraw() {
    run_in_child("frame_cost/full_redraw", COST_TIMEOUT);
}

/// `render` copies back exactly the damaged tiles, at each tile size.
#[test]
fn copy_back() {
    run_in_child("frame_cost/copy_back", COST_TIMEOUT);
}

/// `render_in_place` equals `render` and `cpu` on the generated
/// sequences.
#[test]
fn in_place_generated() {
    run_in_child("in_place/generated", PLAY_TIMEOUT);
}

/// `render_in_place` equals `render` and `cpu` on the multi-app scenes,
/// plain and rounded.
#[test]
fn in_place_multiapp() {
    run_in_child("in_place/multiapp", PLAY_TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use spinext_core::layout::{BatchFill, BatchItem, Entry, Segment};
    use spinext_core::limits::MAX_RECT_COORDINATE;
    use spinext_core::{
        Color, Error, FillRule, Frame, Instance, PreparedFill, RasterId, Rect, Renderer,
        SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::batch::{FillSegments, batch_tables};
    use spinext_metal::model::rasterize;
    use spinext_metal::model::testing::batch_items;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{CHAIN_COUNT_BYTES, FrameLog, Hooks};
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::multiapp::{Config, Granularity, MultiApp};
    use spinext_testkit::scene::FillId;

    use super::common::{
        Case, generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills,
    };
    use super::harness::{NO_DEVICE, PASSED};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        match case {
            "frame_cost/steady" => steady(),
            "frame_cost/added_raster" => added_raster(),
            "frame_cost/full_redraw" => full_redraw(),
            "frame_cost/copy_back" => copy_back(),
            "frame_cost/upload_with_rasters_held" => upload_with_rasters_held(),
            "frame_cost/in_place_returns_early" => in_place_returns_early(),
            "frame_cost/repeated_full_redraw" => repeated_full_redraw(),
            "frame_cost/flush_passes" => flush_passes(),
            "frame_cost/size_change" => size_change(),
            "frame_cost/empty_damage" => empty_damage(),
            "frame_cost/frame_damage_validated" => frame_damage_validated(),
            "frame_cost/read_back_and_waits" => read_back_and_waits(),
            "in_place/generated" => in_place(&generated_cases()),
            "in_place/multiapp" => {
                let mut cases = multiapp_cases(None);
                cases.extend(rounded_multiapp_cases());
                in_place(&cases);
            }
            _ => panic!("unknown GPU case {case}"),
        }
        println!("{PASSED}: {case}");
    }

    /// Renders in place issued back to back: one more than the frame
    /// slots, so that the last waits for the first's slot.
    const GROUP: usize = 3;

    /// The compute passes of a pass with place on the GPU: place, sort,
    /// segment, composite.
    const PASSES: u32 = 4;

    /// The partial damage of the cost cases: 640 × 400 at the surface's
    /// middle.
    fn window(size: SurfaceSize) -> Vec<Rect> {
        let (w, h) = (640, 400);
        let x = (size.width as i32 - w) / 2;
        let y = (size.height as i32 - h) / 2;
        vec![Rect::new(x, y, x + w, y + h)]
    }

    /// The prepared fills of `sequence`, by id.
    fn prepared(sequence: &Sequence) -> BTreeMap<FillId, PreparedFill> {
        sequence_fills(sequence)
            .into_iter()
            .map(|(id, fill)| (id, spinext_core::prepare(&fill).expect("a valid fill")))
            .collect()
    }

    /// Rasterizes every fill of `fills` on `r` in one batch, and returns
    /// the ids by fill.
    fn rasterize_all(
        r: &mut dyn Renderer,
        fills: &BTreeMap<FillId, PreparedFill>,
    ) -> BTreeMap<FillId, RasterId> {
        let list: Vec<PreparedFill> = fills.values().cloned().collect();
        let ids = r.rasterize_all(&list).expect("the fills rasterize");
        fills.keys().copied().zip(ids).collect()
    }

    /// The Glyph multi-app scene's first frame on a fresh renderer that
    /// holds its fills.
    fn glyph_scene() -> (MetalRenderer, Frame, BTreeMap<FillId, PreparedFill>) {
        let case = multiapp_cases(None)
            .into_iter()
            .find(|c| c.name.contains("Glyph"))
            .expect("the Glyph scene");
        let fills = prepared(&case.sequence);
        let mut r = MetalRenderer::new().expect("a Metal device");
        let ids = rasterize_all(&mut r, &fills);
        let frame = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        (r, frame, fills)
    }

    /// The log of `r.render(frame)` with `damage`.
    fn render_log(
        r: &mut MetalRenderer,
        frame: &Frame,
        damage: &[Rect],
        tile: TileSize,
    ) -> FrameLog {
        let mut frame = frame.clone();
        frame.damage = damage.to_vec();
        let mut target = Target::new(frame.size);
        r.render(&frame, tile, &mut target).expect("render");
        r.frame_log()
    }

    /// At each tile size, for the whole surface and a 640 × 400 window:
    /// the second of two identical renders creates no buffer and uses
    /// one command buffer, one wait and [`PASSES`] compute passes; then,
    /// with both frame slots used once, two renders in place issued back
    /// to back create no buffer and wait for nothing.
    fn steady() {
        let (mut r, frame, _) = glyph_scene();
        let size = frame.size;
        for tile in TileSize::ALL {
            for (name, damage) in [
                ("whole", vec![Rect::of_surface(size)]),
                ("640x400", window(size)),
            ] {
                let what = format!("Glyph, T{}, {name}", tile.pixels());
                let first = render_log(&mut r, &frame, &damage, tile);
                let log = render_log(&mut r, &frame, &damage, tile);
                println!("{what}: first {first:?}; steady {log:?}");
                assert_eq!(log.buffers_created, 0, "{what}: steady render: {log:?}");
                assert_eq!(log.command_buffers, 1, "{what}: steady render: {log:?}");
                assert_eq!(log.waits, 1, "{what}: steady render: {log:?}");
                assert_eq!(log.compute_passes, PASSES, "{what}: steady render: {log:?}");

                // Both slots sized for this frame.
                let a = r.render_in_place(&frame, tile, &damage).expect("in place");
                let b = r.render_in_place(&frame, tile, &damage).expect("in place");
                a.wait();
                b.wait();
                let a = r.render_in_place(&frame, tile, &damage).expect("in place");
                let first = r.frame_log();
                let b = r.render_in_place(&frame, tile, &damage).expect("in place");
                let second = r.frame_log();
                a.wait();
                b.wait();
                println!("{what}: in place, back to back: {first:?}; {second:?}");
                for log in [first, second] {
                    assert_eq!(
                        (log.buffers_created, log.command_buffers, log.waits),
                        (0, 1, 0),
                        "{what}: steady render in place: {log:?}"
                    );
                }
            }
        }
    }

    /// The bytes a flush of `fill` alone writes of what describes the
    /// fill (design/007, "Rasterize: deferred, batched, written into the
    /// pool"): its segments, one fill word per segment, its item table
    /// (design/008, "The item table": one [`BatchItem`] per item, as the
    /// model counts them) and its row of the fill table. No raster bytes:
    /// rasterize writes the raster into the pool on the GPU.
    fn batch_bytes(fill: &PreparedFill) -> u64 {
        let segments = rasterize::segments_of(fill);
        let items = batch_items(&segments).len();
        (segments.len() * (size_of::<Segment>() + 4)
            + items * size_of::<BatchItem>()
            + size_of::<BatchFill>()) as u64
    }

    /// The bytes of `fill`'s raster as the model makes it: its entries and
    /// one word per row.
    fn raster_bytes(fill: &PreparedFill) -> u64 {
        let segments = rasterize::segments_of(fill);
        let (raster, _) = rasterize::rasterize(&segments, rasterize::rule_word(fill.rule));
        (raster.entries.len() * size_of::<Entry>() + 4 * raster.header.rows as usize) as u64
    }

    /// At T16, whole and windowed, for the scene's fills with the fewest,
    /// the median and the most segments: a steady render uploads the
    /// frame tables, S bytes; after the fill is queued again (a raster
    /// not in the frame), the next render of the same frame flushes it,
    /// uploading A bytes and creating no buffer; after its release, S
    /// again. A − S − [`batch_bytes`] is the chain's fixed cost (Rules 2):
    /// the same for the three fills, and below the bytes of the smallest
    /// of their rasters, so no raster is uploaded (Rules 4).
    fn added_raster() {
        let (mut r, frame, fills) = glyph_scene();
        let tile = TileSize::ALL[2];
        let mut by_segments: Vec<&PreparedFill> = fills.values().collect();
        by_segments.sort_by_key(|f| rasterize::segments_of(f).len());
        let n = by_segments.len();
        let chosen = [
            ("fewest segments", by_segments[0]),
            ("median", by_segments[n / 2]),
            ("most segments", by_segments[n - 1]),
        ];
        let smallest_raster = chosen
            .iter()
            .map(|(_, f)| raster_bytes(f))
            .min()
            .expect("three fills");
        for (name, damage) in [
            ("whole", vec![Rect::of_surface(frame.size)]),
            ("640x400", window(frame.size)),
        ] {
            let mut residuals = Vec::new();
            for (which, fill) in chosen {
                let what = format!("Glyph, T{}, {name}, the fill of {which}", tile.pixels());
                render_log(&mut r, &frame, &damage, tile);
                let steady = render_log(&mut r, &frame, &damage, tile);
                let id = r.rasterize(fill).expect("rasterize");
                let added = render_log(&mut r, &frame, &damage, tile);
                r.release(id).expect("release");
                let released = render_log(&mut r, &frame, &damage, tile);
                let bytes = batch_bytes(fill);
                let residual = i128::from(added.bytes_uploaded)
                    - i128::from(steady.bytes_uploaded)
                    - i128::from(bytes);
                println!(
                    "{what}: batch {bytes} bytes, residual {residual} (counts words \
                     {CHAIN_COUNT_BYTES}); steady {steady:?}; added {added:?}; released {released:?}"
                );
                assert_eq!(added.buffers_created, 0, "{what}: {added:?}");
                assert_eq!(
                    released.bytes_uploaded, steady.bytes_uploaded,
                    "{what}: a render after a release: {released:?}"
                );
                residuals.push((which, residual));
            }
            let what = format!("Glyph, T{}, {name}", tile.pixels());
            assert!(
                residuals.iter().all(|&(_, x)| x == residuals[0].1),
                "{what}: the residual of a chain by fill: {residuals:?}"
            );
            let residual = residuals[0].1;
            assert!(
                (0..i128::from(smallest_raster)).contains(&residual),
                "{what}: a residual of {residual} bytes against a raster of \
                 {smallest_raster} bytes"
            );
        }
    }

    /// How a full-redraw frame is rendered.
    #[derive(Clone, Copy, Debug)]
    enum Mode {
        /// `render`, waited for.
        Render,
        /// `render_in_place`, then the token's wait.
        InPlace,
    }

    /// What is forced on a fresh renderer before the full redraws.
    #[derive(Clone, Copy, Debug)]
    enum Variant {
        /// Nothing.
        Plain,
        /// A piece capacity that cuts the batch into at least 3 chains.
        Cut,
        /// A pool of 1 entry and 1 row word, so that the first frame grows
        /// it.
        Grown,
    }

    /// The piece bound of `fill` alone, as a flush computes it.
    fn piece_bound(fill: &PreparedFill) -> u64 {
        let segments = rasterize::segments_of(fill);
        batch_tables(&[FillSegments {
            segments: &segments,
            rule: rasterize::rule_word(fill.rule),
            header: 0,
        }])
        .pieces_bound
    }

    /// Renders `frame`, its damage the whole surface, on `r` by `mode`;
    /// asserts one command buffer, one wait through `render` and none in
    /// place, no command buffer of the flush's own, and pixels equal to
    /// `want`'s.
    fn redraw(what: &str, r: &mut MetalRenderer, frame: &Frame, mode: Mode, want: &Target) {
        let size = frame.size;
        let whole = vec![Rect::of_surface(size)];
        let mut frame = frame.clone();
        frame.damage.clone_from(&whole);
        let (log, pixels) = match mode {
            Mode::Render => {
                let mut target = Target::new(size);
                r.render(&frame, TileSize::ALL[2], &mut target)
                    .expect("render");
                (r.frame_log(), target.as_bytes().to_vec())
            }
            Mode::InPlace => {
                let token = r
                    .render_in_place(&frame, TileSize::ALL[2], &whole)
                    .expect("render in place");
                let log = r.frame_log();
                (log, token.pixels())
            }
        };
        let flush = r.flush_log();
        println!("{what}: {log:?}; flush {flush:?}");
        let waits = match mode {
            Mode::Render => 1,
            Mode::InPlace => 0,
        };
        assert_eq!(
            (log.command_buffers, log.waits),
            (1, waits),
            "{what}: command buffers and waits: {log:?}; flush {flush:?}"
        );
        assert_eq!(
            flush.command_buffers, 0,
            "{what}: the flush's own: {flush:?}"
        );
        assert_pixels(what, "full redraw", &pixels, want);
    }

    /// The Glyph scene at 1280 × 800 and T16, on a fresh renderer per
    /// variant and mode: a full redraw (`rasterize_all`, a whole-surface
    /// render); then every raster released and a full redraw again,
    /// which compacts the pool; then every other raster released and its
    /// fill rasterized again, and the frame rendered. Each frame is one
    /// command buffer, waited for once through `render` and not at all in
    /// place, with `cpu`'s pixels; the flushes' chains, growth and
    /// compaction are as the variant forces.
    fn full_redraw() {
        let sequence = MultiApp::new(Config {
            granularity: Granularity::Glyph,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font")
        .record(&[])
        .sequence;
        let fills = prepared(&sequence);
        let size = sequence.initial.frame.size;
        assert_eq!(
            (size.width, size.height),
            (1280, 800),
            "the Glyph scene's size"
        );
        let mut cpu = CpuRenderer::new();
        let cpu_ids = rasterize_all(&mut cpu, &fills);
        let mut cpu_frame = sequence
            .initial
            .to_frame(&cpu_ids)
            .expect("every fill held");
        cpu_frame.damage = vec![Rect::of_surface(size)];
        let mut want = Target::new(size);
        cpu.render(&cpu_frame, TileSize::ALL[2], &mut want)
            .expect("cpu render");

        let bounds: Vec<u64> = fills.values().map(piece_bound).collect();
        let total: u64 = bounds.iter().sum();
        let cut = (total / 5)
            .max(bounds.iter().copied().max().unwrap_or(1))
            .max(1);
        for variant in [Variant::Plain, Variant::Cut, Variant::Grown] {
            for mode in [Mode::Render, Mode::InPlace] {
                let what = format!("Glyph, {variant:?}, {mode:?}");
                let mut r = MetalRenderer::new().expect("a Metal device");
                match variant {
                    Variant::Plain => {}
                    Variant::Cut => r.force_piece_capacity(cut as u32),
                    Variant::Grown => r.force_pool_capacity(1, 1),
                }
                let to_frame = |ids: &BTreeMap<FillId, RasterId>| {
                    sequence.initial.to_frame(ids).expect("every fill held")
                };

                let mut ids = rasterize_all(&mut r, &fills);
                let first = format!("{what}, first full redraw");
                redraw(&first, &mut r, &to_frame(&ids), mode, &want);
                let flush = r.flush_log();
                assert_eq!(flush.chunked_fills, 0, "{first}: {flush:?}");
                match variant {
                    Variant::Cut => assert!(flush.chains >= 3, "{first}: {flush:?}"),
                    _ => assert_eq!(flush.chains, 1, "{first}: {flush:?}"),
                }
                if matches!(variant, Variant::Grown) {
                    assert!(r.pool_log().grows > 0, "{first}: {:?}", r.pool_log());
                }

                for id in ids.values() {
                    r.release(*id).expect("release");
                }
                let compactions = r.pool_log().compactions;
                ids = rasterize_all(&mut r, &fills);
                let again = format!("{what}, full redraw after releasing all");
                redraw(&again, &mut r, &to_frame(&ids), mode, &want);
                assert_eq!(
                    r.pool_log().compactions,
                    compactions + 1,
                    "{again}: {:?}",
                    r.pool_log()
                );

                let half: BTreeMap<FillId, PreparedFill> = fills
                    .iter()
                    .step_by(2)
                    .map(|(&id, f)| (id, f.clone()))
                    .collect();
                for id in half.keys() {
                    r.release(ids[id]).expect("release");
                }
                ids.extend(rasterize_all(&mut r, &half));
                let more = format!("{what}, {} fills rasterized again", half.len());
                redraw(&more, &mut r, &to_frame(&ids), mode, &want);
            }
        }
    }

    /// For each case at each tile size, with every fill held from the
    /// start: frame 0 with the whole surface damaged, then each step's
    /// damage. `render` and `cpu` render each frame onto carried targets;
    /// one renderer renders each frame in place and waits; another
    /// issues the frames [`GROUP`] at a time, back to back, and waits for
    /// the last. After each frame (each group), the target buffers equal
    /// `render`'s target and `cpu`'s.
    fn in_place(cases: &[Case]) {
        for case in cases {
            let fills = prepared(&case.sequence);
            for tile in TileSize::ALL {
                let what = format!("{}, T{}", case.name, tile.pixels());
                let mut cpu = CpuRenderer::new();
                let mut waited = MetalRenderer::new().expect("a Metal device");
                let mut single = MetalRenderer::new().expect("a Metal device");
                let mut backed = MetalRenderer::new().expect("a Metal device");
                let cpu_ids = rasterize_all(&mut cpu, &fills);
                let ids = rasterize_all(&mut waited, &fills);
                assert_eq!(ids, rasterize_all(&mut single, &fills), "{what}: ids");
                assert_eq!(ids, rasterize_all(&mut backed, &fills), "{what}: ids");
                let size = case.sequence.initial.frame.size;
                let mut cpu_target = Target::new(size);
                let mut target = Target::new(size);
                let mut grouped = Vec::with_capacity(GROUP);
                for (k, scene) in case.sequence.scenes().enumerate() {
                    let what = format!("{what}, frame {k}");
                    let damage = if k == 0 {
                        vec![Rect::of_surface(size)]
                    } else {
                        scene.frame.damage.clone()
                    };
                    let mut cpu_frame = scene.to_frame(&cpu_ids).expect("every fill held");
                    cpu_frame.damage.clone_from(&damage);
                    let mut frame = scene.to_frame(&ids).expect("every fill held");
                    frame.damage.clone_from(&damage);
                    cpu.render(&cpu_frame, tile, &mut cpu_target)
                        .expect("cpu render");
                    waited.render(&frame, tile, &mut target).expect("render");
                    let cmp = compare_exact(&target, &cpu_target);
                    assert!(cmp.equal(), "{what}: render differs from cpu: {cmp}");

                    let one = single
                        .render_in_place(&frame, tile, &damage)
                        .expect("render in place");
                    assert_pixels(&what, "in place", &one.pixels(), &target);

                    // Frames 3m, 3m + 1 and 3m + 2 back to back: the
                    // third reuses the first's frame slot.
                    grouped.push(
                        backed
                            .render_in_place(&frame, tile, &damage)
                            .expect("render in place"),
                    );
                    if grouped.len() == GROUP {
                        let last = grouped.last().expect("a render");
                        assert_pixels(&what, "back to back", &last.pixels(), &target);
                        grouped.clear();
                    }
                }
                if let Some(last) = grouped.last() {
                    assert_pixels(&what, "the last group", &last.pixels(), &target);
                }
                println!("{what}: in place equals render and cpu, singly and three back to back");
            }
        }
    }

    /// `pixels` equal `target`'s bytes (which equal `cpu`'s).
    #[track_caller]
    fn assert_pixels(what: &str, how: &str, pixels: &[u8], target: &Target) {
        let expected = target.as_bytes();
        assert_eq!(pixels.len(), expected.len(), "{what}: {how}: pixel bytes");
        if let Some(at) = pixels.iter().zip(expected).position(|(a, b)| a != b) {
            let w = target.size().width as usize;
            let (x, y) = ((at / 4) % w, (at / 4) / w);
            panic!(
                "{what}: {how}: the target buffer differs from render's at ({x}, {y}): \
                 {:?} against {:?}",
                &pixels[at - at % 4..][..4],
                &expected[at - at % 4..][..4]
            );
        }
    }

    /// The copy back's sentinel: a colour no render of these scenes
    /// writes.
    const SENTINEL: Color = Color::new(1, 1, 1, 1);

    /// The damage sets of `copy_back` on a surface of `columns` × `rows`
    /// tiles, as tiles (tx, ty), each with its name.
    fn copy_back_sets(columns: u32, rows: u32) -> Vec<(&'static str, Vec<(u32, u32)>)> {
        let row = |ty: u32, xs: &mut dyn Iterator<Item = u32>| -> Vec<(u32, u32)> {
            xs.map(|tx| (tx, ty)).collect()
        };
        let all = (0..rows)
            .flat_map(|ty| (0..columns).map(move |tx| (tx, ty)))
            .collect::<Vec<_>>();
        let full = |ty: u32| (0..columns).map(move |tx| (tx, ty));
        let mut below_full = row(rows - 2, &mut (0..columns));
        below_full.extend(row(rows - 1, &mut (0..columns)));
        vec![
            ("a single tile", vec![(1, 1)]),
            ("a full tile row", row(2, &mut (0..columns))),
            ("the whole surface", all.clone()),
            (
                "two runs separated by one tile",
                row(3, &mut (1..3).chain(4..7)),
            ),
            (
                "a row but one tile",
                row(3, &mut (0..columns).filter(|&tx| tx != 2)),
            ),
            ("a row but its last tile", row(3, &mut (0..columns - 1))),
            (
                "a run to the partial right-edge tile",
                row(1, &mut (columns - 3..columns)),
            ),
            (
                "the bottom partial tile row",
                row(rows - 1, &mut (0..columns)),
            ),
            ("full rows down to the bottom", below_full),
            (
                "a run in the bottom partial tile row",
                row(rows - 1, &mut (2..5)),
            ),
            (
                "full rows around a row but one tile",
                (4..7)
                    .flat_map(|ty| (0..columns).map(move |tx| (tx, ty)))
                    .filter(|&(tx, ty)| !(ty == 5 && tx == columns - 1))
                    .collect(),
            ),
            (
                "full row 0, an undamaged row, a full row",
                [0, 2].into_iter().flat_map(full).collect(),
            ),
            (
                "a full row followed by a run in the next row",
                full(1).chain(row(2, &mut (1..4))).collect(),
            ),
            (
                "a full row, an undamaged row, a run",
                full(1).chain(row(3, &mut (1..4))).collect(),
            ),
            (
                "full rows from row 1 ending above the bottom",
                (1..4).flat_map(full).collect(),
            ),
            (
                "full rows ending in the bottom partial row, an undamaged row above",
                [rows - 4, rows - 2, rows - 1]
                    .into_iter()
                    .flat_map(full)
                    .collect(),
            ),
            (
                "three separated groups of full rows",
                [0, 2, 3, 4, 7, 8].into_iter().flat_map(full).collect(),
            ),
            (
                "a checkerboard",
                all.into_iter()
                    .filter(|&(tx, ty)| (tx + ty) % 2 == 0)
                    .collect(),
            ),
        ]
    }

    /// At each tile size, on the Glyph scene cut to a surface whose size
    /// is not a multiple of any tile size: `render` with each damage set
    /// of [`copy_back_sets`] into a target filled with [`SENTINEL`]
    /// leaves `cpu`'s pixels in the damaged tiles and the sentinel
    /// elsewhere.
    fn copy_back() {
        let (mut r, mut frame, fills) = glyph_scene();
        let size = SurfaceSize::new(1001, 999);
        frame.size = size;
        let mut cpu = CpuRenderer::new();
        let cpu_ids = rasterize_all(&mut cpu, &fills);
        let case = multiapp_cases(None)
            .into_iter()
            .find(|c| c.name.contains("Glyph"))
            .expect("the Glyph scene");
        let mut cpu_frame = case
            .sequence
            .initial
            .to_frame(&cpu_ids)
            .expect("every fill held");
        cpu_frame.size = size;
        cpu_frame.damage = vec![Rect::of_surface(size)];
        for tile in TileSize::ALL {
            let t = tile.pixels();
            let mut want = Target::new(size);
            cpu.render(&cpu_frame, tile, &mut want).expect("cpu render");
            let (columns, rows) = (size.width.div_ceil(t), size.height.div_ceil(t));
            assert!(
                !size.width.is_multiple_of(t) && !size.height.is_multiple_of(t),
                "partial edge tiles"
            );
            for (name, tiles) in copy_back_sets(columns, rows) {
                let what = format!("T{t}, {name}");
                let mut damaged = vec![false; (columns * rows) as usize];
                frame.damage = tiles
                    .iter()
                    .map(|&(tx, ty)| {
                        damaged[(ty * columns + tx) as usize] = true;
                        let (x, y) = ((tx * t) as i32, (ty * t) as i32);
                        Rect::new(x, y, x + t as i32, y + t as i32)
                    })
                    .collect();
                let mut target = Target::filled(size, SENTINEL);
                r.render(&frame, tile, &mut target)
                    .unwrap_or_else(|e| panic!("{what}: render: {e}"));
                for y in 0..size.height {
                    for x in 0..size.width {
                        let (got, inside) = (
                            target.pixel(x, y),
                            damaged[((y / t) * columns + x / t) as usize],
                        );
                        let expected = if inside { want.pixel(x, y) } else { SENTINEL };
                        assert_eq!(
                            got, expected,
                            "{what}: pixel ({x}, {y}), in a damaged tile: {inside}"
                        );
                    }
                }
            }
            println!("T{t}: the copy back writes exactly the damaged tiles");
        }
    }

    /// The Glyph multi-app scene's case.
    fn glyph_case() -> Case {
        multiapp_cases(None)
            .into_iter()
            .find(|c| c.name.contains("Glyph"))
            .expect("the Glyph scene")
    }

    /// The pixels of D_T: of the tiles that `damage` touches, inside the
    /// surface (R43).
    fn damaged_pixels(damage: &[Rect], tile: TileSize, size: SurfaceSize) -> u64 {
        let t = tile.pixels() as i64;
        let (w, h) = (i64::from(size.width), i64::from(size.height));
        let (columns, rows) = ((w + t - 1) / t, (h + t - 1) / t);
        let mut damaged = vec![false; (columns * rows) as usize];
        for r in damage {
            let (x0, y0) = (i64::from(r.x0).max(0), i64::from(r.y0).max(0));
            let (x1, y1) = (i64::from(r.x1).min(w), i64::from(r.y1).min(h));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            for ty in y0 / t..(y1 + t - 1) / t {
                for tx in x0 / t..(x1 + t - 1) / t {
                    damaged[(ty * columns + tx) as usize] = true;
                }
            }
        }
        let mut pixels = 0;
        for ty in 0..rows {
            for tx in 0..columns {
                if damaged[(ty * columns + tx) as usize] {
                    pixels += (t.min(w - tx * t) * t.min(h - ty * t)) as u64;
                }
            }
        }
        pixels
    }

    /// `pixels` equal `expected`, both W × H `RGBA8` pixels of a surface
    /// `width` wide.
    #[track_caller]
    fn assert_bytes(what: &str, pixels: &[u8], expected: &[u8], width: u32) {
        assert_eq!(pixels.len(), expected.len(), "{what}: pixel bytes");
        if let Some(at) = pixels.iter().zip(expected).position(|(a, b)| a != b) {
            let w = width as usize;
            let (x, y) = ((at / 4) % w, (at / 4) / w);
            panic!(
                "{what}: differs at ({x}, {y}): {:?} against {:?}",
                &pixels[at - at % 4..][..4],
                &expected[at - at % 4..][..4]
            );
        }
    }

    /// `cpu`'s render of `sequence`'s first frame at `size` with
    /// `damage`, onto a zeroed target.
    fn cpu_first_frame(
        sequence: &Sequence,
        fills: &BTreeMap<FillId, PreparedFill>,
        size: SurfaceSize,
        damage: Vec<Rect>,
        tile: TileSize,
    ) -> Target {
        let mut cpu = CpuRenderer::new();
        let ids = rasterize_all(&mut cpu, fills);
        let mut frame = sequence.initial.to_frame(&ids).expect("every fill held");
        frame.size = size;
        frame.damage = damage;
        let mut want = Target::new(size);
        cpu.render(&frame, tile, &mut want).expect("cpu render");
        want
    }

    /// At T16 with whole-surface damage: S, the bytes a steady render of
    /// the Glyph scene uploads; then the Line scene's fills rasterized
    /// (none of them in the frame) and flushed by one render; then S′,
    /// the steady render's bytes again. S′ == S: a frame uploads only
    /// what describes it (design/007, Rules 4), the same instances and
    /// groups, whatever the rasters held (Goals 3).
    fn upload_with_rasters_held() {
        let (mut r, frame, _) = glyph_scene();
        let tile = TileSize::ALL[2];
        let whole = vec![Rect::of_surface(frame.size)];
        render_log(&mut r, &frame, &whole, tile);
        let before = render_log(&mut r, &frame, &whole, tile);
        let line = multiapp_cases(None)
            .into_iter()
            .find(|c| c.name.contains("Line"))
            .expect("the Line scene");
        let line_fills = prepared(&line.sequence);
        rasterize_all(&mut r, &line_fills);
        render_log(&mut r, &frame, &whole, tile);
        assert_eq!(
            r.flush_log().fills as usize,
            line_fills.len(),
            "the Line scene's fills flushed: {:?}",
            r.flush_log()
        );
        render_log(&mut r, &frame, &whole, tile);
        let after = render_log(&mut r, &frame, &whole, tile);
        println!(
            "Glyph, T16, whole: steady {before:?}; with {} more rasters held {after:?}",
            line_fills.len()
        );
        assert_eq!(
            after.bytes_uploaded, before.bytes_uploaded,
            "a steady frame's upload with the Line scene's rasters held: {after:?}, \
             before {before:?}"
        );
    }

    /// The renders in place issued in [`in_place_returns_early`].
    const EARLY: usize = 5;

    /// (a) The Glyph scene at T4 with whole-surface damage, its fills
    /// flushed by one `render`: [`EARLY`] renders in place, each waited
    /// for before the next is issued, so that each starts on an idle
    /// queue; at least one is not complete when `render_in_place`
    /// returns, and each encodes [`PASSES`] compute passes ("The frame").
    /// The GPU's work is milliseconds and the CPU's between its commit
    /// and its return microseconds, so a render that returns complete
    /// has waited for its own frame; one in five leaves room for a
    /// correct renderer outrun by the GPU. (b) A full redraw in place,
    /// carrying the flush of every fill, is not complete when it returns.
    fn in_place_returns_early() {
        let (mut r, frame, _) = glyph_scene();
        let tile = TileSize::ALL[0];
        let whole = vec![Rect::of_surface(frame.size)];
        render_log(&mut r, &frame, &whole, tile);
        let mut running = Vec::with_capacity(EARLY);
        for n in 0..EARLY {
            let token = r.render_in_place(&frame, tile, &whole).expect("in place");
            let done = token.is_complete();
            let log = r.frame_log();
            token.wait();
            println!("Glyph, T4, render in place {n}: complete on return {done}; {log:?}");
            assert_eq!(
                log.compute_passes, PASSES,
                "render in place {n}: compute passes: {log:?}"
            );
            running.push(!done);
        }
        assert!(
            running.contains(&true),
            "every render in place was complete when it returned: {running:?}"
        );

        let (mut r, frame, fills) = glyph_scene();
        let whole = vec![Rect::of_surface(frame.size)];
        let token = r
            .render_in_place(&frame, TileSize::ALL[2], &whole)
            .expect("in place");
        let done = token.is_complete();
        let flush = r.flush_log();
        token.wait();
        println!("Glyph, T16, a full redraw in place: complete on return {done}; flush {flush:?}");
        assert_eq!(flush.fills as usize, fills.len(), "the flush: {flush:?}");
        assert!(
            !done,
            "a full redraw in place was complete when it returned"
        );
    }

    /// The cycles of [`repeated_full_redraw`].
    const CYCLES: u32 = 4;

    /// The Glyph scene at T16, through `render` and in place, each on a
    /// fresh renderer: [`CYCLES`] cycles of every raster released (from
    /// the second), `rasterize_all` of the scene's fills and a
    /// whole-surface render. From the second cycle each flush compacts
    /// (the holes exceed the live size, Q4), the first of them making the
    /// compaction's spare set. From the third cycle on, every buffer is
    /// sized: the cycle creates no buffer (Goals 3, Rules 3), in the frame
    /// or its flush, and grows no pool. Every cycle is one command buffer,
    /// waited for once through `render` and not at all in place, with
    /// `cpu`'s pixels.
    fn repeated_full_redraw() {
        let case = glyph_case();
        let fills = prepared(&case.sequence);
        let size = case.sequence.initial.frame.size;
        let whole = vec![Rect::of_surface(size)];
        let tile = TileSize::ALL[2];
        let want = cpu_first_frame(&case.sequence, &fills, size, whole.clone(), tile);
        for mode in [Mode::Render, Mode::InPlace] {
            let mut r = MetalRenderer::new().expect("a Metal device");
            let mut held: Option<BTreeMap<FillId, RasterId>> = None;
            for cycle in 1..=CYCLES {
                let what = format!("Glyph, {mode:?}, cycle {cycle}");
                if let Some(ids) = &held {
                    for id in ids.values() {
                        r.release(*id).expect("release");
                    }
                }
                let pool = r.pool_log();
                let ids = rasterize_all(&mut r, &fills);
                let mut frame = case
                    .sequence
                    .initial
                    .to_frame(&ids)
                    .expect("every fill held");
                frame.damage.clone_from(&whole);
                let (log, pixels) = match mode {
                    Mode::Render => {
                        let mut target = Target::new(size);
                        r.render(&frame, tile, &mut target).expect("render");
                        (r.frame_log(), target.as_bytes().to_vec())
                    }
                    Mode::InPlace => {
                        let token = r.render_in_place(&frame, tile, &whole).expect("in place");
                        let log = r.frame_log();
                        (log, token.pixels())
                    }
                };
                let flush = r.flush_log();
                let after = r.pool_log();
                println!("{what}: {log:?}; flush {flush:?}; pool {after:?}");
                assert_eq!(flush.fills as usize, fills.len(), "{what}: {flush:?}");
                assert_eq!(
                    after.compactions,
                    cycle - 1,
                    "{what}: a compaction per cycle after the first: {after:?}"
                );
                let waits = match mode {
                    Mode::Render => 1,
                    Mode::InPlace => 0,
                };
                assert_eq!(
                    (log.command_buffers, log.waits),
                    (1, waits),
                    "{what}: command buffers and waits: {log:?}"
                );
                if cycle >= 3 {
                    assert_eq!(log.buffers_created, 0, "{what}: {log:?}");
                    assert_eq!(flush.buffers_created, 0, "{what}: {flush:?}");
                    assert_eq!(after.grows, pool.grows, "{what}: pool growth: {after:?}");
                }
                assert_bytes(&what, &pixels, want.as_bytes(), size.width);
                held = Some(ids);
            }
        }
    }

    /// The sorted bits of the piece key of one chain of `fills`.
    fn batch_sorted_bits(fills: &[PreparedFill]) -> u32 {
        let segments: Vec<Vec<Segment>> = fills.iter().map(rasterize::segments_of).collect();
        let tables: Vec<FillSegments<'_>> = segments
            .iter()
            .zip(fills)
            .enumerate()
            .map(|(n, (segments, f))| FillSegments {
                segments,
                rule: rasterize::rule_word(f.rule),
                header: n as u32,
            })
            .collect();
        batch_tables(&tables).key.sorted_bits()
    }

    /// A frame of `size` placing each of `ids` once, unmoved, opaque and
    /// unclipped, its damage the whole surface.
    fn frame_of(size: SurfaceSize, ids: &[RasterId]) -> Frame {
        let mut frame = Frame::new(size, Color::new(250, 250, 250, 255));
        frame.instances = ids
            .iter()
            .map(|&raster| Instance {
                raster,
                dx: 0,
                dy: 0,
                color: Color::new(20, 40, 160, 255),
                opacity: 255,
                clip: Rect::new(-(1 << 20), -(1 << 20), 1 << 20, 1 << 20),
                group: 0,
            })
            .collect();
        frame.damage = vec![Rect::of_surface(size)];
        frame
    }

    /// A fill inside one pixel: its batch alone has one fill, one row and
    /// one column, so its piece key has no sorted bits.
    fn one_pixel_fill() -> PreparedFill {
        PreparedFill {
            segments: vec![
                spinext_core::Segment::new(2, 2, 20, 4),
                spinext_core::Segment::new(20, 4, 4, 20),
                spinext_core::Segment::new(4, 20, 2, 2),
            ],
            rule: FillRule::NonZero,
        }
    }

    /// On a fresh renderer per batch whose pool holds the batch without
    /// growing, at T16 with whole-surface damage: a frame placing the
    /// first fill, the first 40 or every fill of the Glyph scene (as
    /// `gpu_batch.rs`'s dispatch case picks them) carries their flush as
    /// one chain. The flush's compute passes are design/007's table
    /// ("The frame"): emit, the sort and reduce, 3, for every batch whose
    /// key has sorted bits, so the same for the three (Goals 3, Rules 2);
    /// 2 for a fill inside one pixel, whose key has none. The frame's own
    /// passes are [`PASSES`].
    fn flush_passes() {
        let case = glyph_case();
        let fills: Vec<PreparedFill> = prepared(&case.sequence).into_values().collect();
        let size = case.sequence.initial.frame.size;
        let tile = TileSize::ALL[2];
        let one_pixel = [one_pixel_fill()];
        let batches: [(&str, &[PreparedFill]); 4] = [
            ("the first fill", &fills[..1]),
            ("the first 40 fills", &fills[..40]),
            ("every fill", &fills[..]),
            ("a fill inside one pixel", &one_pixel[..]),
        ];
        for (name, batch) in batches {
            let what = format!("Glyph, {name}");
            let sorted = batch_sorted_bits(batch);
            let mut r = MetalRenderer::new().expect("a Metal device");
            r.force_pool_capacity(1 << 18, 1 << 16);
            let ids = r.rasterize_all(batch).expect("the fills rasterize");
            let frame = frame_of(size, &ids);
            let mut target = Target::new(size);
            r.render(&frame, tile, &mut target).expect("render");
            let (log, flush, pool) = (r.frame_log(), r.flush_log(), r.pool_log());
            println!("{what}: sorted bits {sorted}; {log:?}; flush {flush:?}; pool {pool:?}");
            assert_eq!(
                (flush.fills as usize, flush.chains, flush.command_buffers),
                (batch.len(), 1, 0),
                "{what}: one chain in the frame's command buffer: {flush:?}"
            );
            assert_eq!(
                (pool.grows, pool.compactions),
                (0, 0),
                "{what}: no pool growth or compaction: {pool:?}"
            );
            if name.contains("one pixel") {
                assert_eq!(sorted, 0, "{what}: sorted bits");
            } else {
                assert!(sorted > 0, "{what}: sorted bits");
            }
            let want = if sorted > 0 { 3 } else { 2 };
            assert_eq!(
                flush.compute_passes, want,
                "{what}: the flush's passes: {flush:?}"
            );
            assert_eq!(
                log.compute_passes, PASSES,
                "{what}: the frame's passes: {log:?}"
            );
        }
    }

    /// The Glyph scene in place at T16: on a surface of 1280 × 800 with
    /// whole-surface damage, waited for; then the same frame at
    /// 1001 × 999, fewer pixels than the first surface's, with tile
    /// (0, 0) damaged. The target buffer is made, zeroed, at the new size
    /// (`render_in_place()`'s doc): the token's size is 1001 × 999, its
    /// pixels are `cpu`'s in tile (0, 0) and zero elsewhere (`InPlace`'s
    /// doc: what renders since the last size change left, or zero).
    fn size_change() {
        let (mut r, frame, fills) = glyph_scene();
        let tile = TileSize::ALL[2];
        let mut big = frame.clone();
        big.size = SurfaceSize::new(1280, 800);
        let whole = vec![Rect::of_surface(big.size)];
        r.render_in_place(&big, tile, &whole)
            .expect("in place")
            .wait();
        let size = SurfaceSize::new(1001, 999);
        let mut small = frame.clone();
        small.size = size;
        let t = tile.pixels();
        let first = vec![Rect::new(0, 0, t as i32, t as i32)];
        let token = r.render_in_place(&small, tile, &first).expect("in place");
        assert_eq!(token.size(), size, "the token's size");
        let pixels = token.pixels();
        let want = cpu_first_frame(
            &glyph_case().sequence,
            &fills,
            size,
            vec![Rect::of_surface(size)],
            tile,
        );
        let mut expected = vec![0u8; 4 * size.width as usize * size.height as usize];
        let row = 4 * t as usize;
        for y in 0..t as usize {
            let at = 4 * y * size.width as usize;
            expected[at..at + row].copy_from_slice(&want.as_bytes()[at..at + row]);
        }
        assert_bytes(
            "Glyph at 1001 × 999 after 1280 × 800, tile (0, 0) damaged",
            &pixels,
            &expected,
            size.width,
        );
    }

    /// Generated sequence 1's first frame A at T8, in place with
    /// whole-surface damage, waited for; then frame B, A with another
    /// background and its own damage the whole surface, in place with an
    /// empty damage argument and no fill queued. The argument is the
    /// damage rendered (`render_in_place()`'s doc), so D_T is empty (R43):
    /// B commits no command buffer and encodes no pass, its token is
    /// complete at once, and its pixels are A's, `cpu`'s.
    fn empty_damage() {
        let case = &generated_cases()[1];
        let fills = prepared(&case.sequence);
        let tile = TileSize::ALL[1];
        let mut r = MetalRenderer::new().expect("a Metal device");
        let ids = rasterize_all(&mut r, &fills);
        let mut a = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        let size = a.size;
        let whole = vec![Rect::of_surface(size)];
        a.damage.clone_from(&whole);
        r.render_in_place(&a, tile, &whole)
            .expect("in place")
            .wait();
        let mut b = a.clone();
        b.background = Color::new(200, 40, 90, 255);
        let token = r.render_in_place(&b, tile, &[]).expect("in place");
        let log = r.frame_log();
        let what = format!("{}, T8, an empty damage argument", case.name);
        println!("{what}: {log:?}");
        assert_eq!(
            (log.command_buffers, log.compute_passes),
            (0, 0),
            "{what}: {log:?}"
        );
        assert!(token.is_complete(), "{what}: complete at once");
        let want = cpu_first_frame(&case.sequence, &fills, size, whole, tile);
        assert_bytes(&what, &token.pixels(), want.as_bytes(), size.width);
    }

    /// Generated sequence 0's first frame with its own damage out of
    /// range and a valid damage argument: `render_in_place` validates as
    /// `render` does (its doc), so it fails with `DamageOutOfRange` for
    /// the frame's rectangle.
    fn frame_damage_validated() {
        let case = &generated_cases()[0];
        let fills = prepared(&case.sequence);
        let mut r = MetalRenderer::new().expect("a Metal device");
        let ids = rasterize_all(&mut r, &fills);
        let mut frame = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        let bad = Rect::new(0, 0, MAX_RECT_COORDINATE + 1, 8);
        frame.damage = vec![bad];
        let got = r.render_in_place(&frame, TileSize::ALL[1], &[Rect::new(0, 0, 8, 8)]);
        match got {
            Err(Error::DamageOutOfRange { index: 0, rect }) if rect == bad => {}
            Err(e) => panic!("the frame's own damage out of range: {e:?}"),
            Ok(_) => panic!("the frame's own damage out of range: Ok"),
        }
    }

    /// The Glyph scene, as `FrameLog`'s docs of `bytes_read_back`,
    /// `waits_made` and `waits` state:
    /// - at each tile size, whole and windowed, a steady `render` makes
    ///   one wait (its own) and reads back the pixels of D_T it copies,
    ///   4 bytes each, and one error word per pass;
    /// - two renders in place issued and waited for, then two more, each
    ///   waited for before the next: each of the two reuses a frame slot
    ///   whose last render was in place and unread, and so makes one
    ///   wait (that slot's), which does not block, and reads that
    ///   render's error word, 4 bytes for its one pass;
    /// - on a fresh renderer, a render in place after an explicit flush,
    ///   and one carrying the flush of every fill, read nothing back and
    ///   wait for nothing (design/007: "neither the flush nor the frame
    ///   reads anything back").
    fn read_back_and_waits() {
        let (mut r, frame, fills) = glyph_scene();
        let size = frame.size;
        for tile in TileSize::ALL {
            for (name, damage) in [
                ("whole", vec![Rect::of_surface(size)]),
                ("640x400", window(size)),
            ] {
                let what = format!("Glyph, T{}, {name}, a steady render", tile.pixels());
                render_log(&mut r, &frame, &damage, tile);
                let log = render_log(&mut r, &frame, &damage, tile);
                let passes = r.key_log().passes.len() as u64;
                let pixels = damaged_pixels(&damage, tile, size);
                println!("{what}: {pixels} pixels, {passes} passes; {log:?}");
                assert_eq!(log.waits_made, 1, "{what}: {log:?}");
                assert_eq!(
                    log.bytes_read_back,
                    4 * pixels + 4 * passes,
                    "{what}: {pixels} pixels and {passes} passes: {log:?}"
                );
            }
        }

        let tile = TileSize::ALL[2];
        let whole = vec![Rect::of_surface(size)];
        let a = r.render_in_place(&frame, tile, &whole).expect("in place");
        let b = r.render_in_place(&frame, tile, &whole).expect("in place");
        a.wait();
        b.wait();
        for n in 0..2 {
            let what = format!("Glyph, T16, whole, steady render in place {n}");
            let passes = r.key_log().passes.len();
            assert_eq!(passes, 1, "{what}: the reused render's passes");
            let token = r.render_in_place(&frame, tile, &whole).expect("in place");
            let log = r.frame_log();
            token.wait();
            println!("{what}: {log:?}");
            assert_eq!(
                (log.waits_made, log.bytes_read_back, log.waits),
                (1, 4, 0),
                "{what}: waits made, bytes read back, waits that blocked: {log:?}"
            );
        }

        let (mut r, frame, _) = glyph_scene();
        r.flush();
        let token = r.render_in_place(&frame, tile, &whole).expect("in place");
        let log = r.frame_log();
        token.wait();
        let what = "Glyph, T16, whole, in place on a fresh renderer after its flush";
        println!("{what}: {log:?}");
        assert_eq!(
            (log.bytes_read_back, log.waits_made),
            (0, 0),
            "{what}: {log:?}"
        );

        let (mut r, frame, _) = glyph_scene();
        let token = r.render_in_place(&frame, tile, &whole).expect("in place");
        let (log, flush) = (r.frame_log(), r.flush_log());
        token.wait();
        let what = "Glyph, T16, whole, in place on a fresh renderer carrying its flush";
        println!("{what}: {log:?}; flush {flush:?}");
        assert_eq!(flush.fills as usize, fills.len(), "{what}: {flush:?}");
        assert_eq!(
            (log.bytes_read_back, log.waits_made),
            (0, 0),
            "{what}: {log:?}"
        );
    }
}
