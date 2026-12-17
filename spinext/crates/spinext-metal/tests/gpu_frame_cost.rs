// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a frame costs in GPU objects, and the render that stays on the
//! GPU (design/007, step p2), as cases of the GPU harness (`harness`,
//! described in `gpu.rs`): in a child process under API and shader
//! validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - A steady retained frame (the same frame rendered again) creates no
//!   buffer, commits one command buffer, waits once and encodes four
//!   compute passes; rendered in place it waits for nothing.
//! - A frame after one added raster uploads the frame tables and the
//!   new fill's segments and batch tables (its queued rasterize), and no
//!   raster bytes; after its release, only the frame tables.
//! - `render_in_place` followed by its wait leaves the pixels of
//!   `render` and of `cpu`, on the generated sequences and the multi-app
//!   scenes (plain and rounded) at each tile size, with each step's
//!   partial damage, both waited for one at a time and issued three at a
//!   time back to back.
//! - A full redraw of the Glyph scene (every raster released,
//!   `rasterize_all`, a whole-surface render) is one command buffer,
//!   waited for once through `render` and not at all through
//!   `render_in_place` (design/007, step p7), and its pixels equal
//!   `cpu`'s: as it comes, with the batch cut into several chains, with
//!   a pool growth, with a compaction; and so is each frame of
//!   rasterize, render, rasterize more, render again.
//!
//! Mutations checked: a frame table written into a new buffer each
//! render (`Persistent::write` dropping the buffer first) fails `steady`
//! on buffers created; `render_in_place` waiting for its own pass fails
//! `steady` on the in-place waits; an `InPlace` that does not wait for
//! the renders issued before it fails `in_place/generated` back to back
//! (GPU writes reach the CPU when their own command buffer completes);
//! composite left out of the pass fails `in_place/generated` on pixels.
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
//! finished by the time a third is encoded.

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

/// A frame after one added raster uploads the frame tables and the new
/// fill's segments and batch tables, and no raster bytes.
#[test]
fn added_raster() {
    run_in_child("frame_cost/added_raster", COST_TIMEOUT);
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

    use spinext_core::layout::{BatchFill, BatchItem, Segment};
    use spinext_core::{
        Color, Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::batch::{FillSegments, batch_tables};
    use spinext_metal::model::rasterize;
    use spinext_metal::model::testing::batch_items;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{CHAIN_COUNT_BYTES, FrameLog};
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

    /// The bytes a flush of `fill` alone writes (design/007, "Rasterize:
    /// deferred, batched, written into the pool"): its segments, one fill
    /// word per segment, its item table (design/008, "The item table":
    /// one [`BatchItem`] per item, as the model counts them), its row of
    /// the fill table and the chain's counts words. No raster bytes:
    /// rasterize writes the raster into the pool on the GPU.
    fn batch_bytes(fill: &PreparedFill) -> u64 {
        let segments = rasterize::segments_of(fill);
        let items = batch_items(&segments).len();
        (segments.len() * (size_of::<Segment>() + 4)
            + items * size_of::<BatchItem>()
            + size_of::<BatchFill>()) as u64
            + CHAIN_COUNT_BYTES
    }

    /// At T16, whole and windowed: a steady render uploads the frame
    /// tables, S bytes; after one more fill is queued (one not in the
    /// frame), the next render of the same frame flushes it, uploading S
    /// plus that fill's segments, items and batch tables and none of its
    /// raster, and creates no buffer; after its release, S again.
    fn added_raster() {
        let (mut r, frame, fills) = glyph_scene();
        let tile = TileSize::ALL[2];
        let fill = fills.values().next().expect("a fill");
        let bytes = batch_bytes(fill);
        for (name, damage) in [
            ("whole", vec![Rect::of_surface(frame.size)]),
            ("640x400", window(frame.size)),
        ] {
            let what = format!("Glyph, T{}, {name}", tile.pixels());
            render_log(&mut r, &frame, &damage, tile);
            let steady = render_log(&mut r, &frame, &damage, tile);
            let id = r.rasterize(fill).expect("rasterize");
            let added = render_log(&mut r, &frame, &damage, tile);
            r.release(id).expect("release");
            let released = render_log(&mut r, &frame, &damage, tile);
            println!(
                "{what}: batch {bytes} bytes; steady {steady:?}; added {added:?}; \
                 released {released:?}"
            );
            assert_eq!(
                added.bytes_uploaded,
                steady.bytes_uploaded + bytes,
                "{what}: a render after one queued fill of {bytes} batch bytes: {added:?}, \
                 steady {steady:?}"
            );
            assert_eq!(added.buffers_created, 0, "{what}: {added:?}");
            assert_eq!(
                released.bytes_uploaded, steady.bytes_uploaded,
                "{what}: a render after a release: {released:?}"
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
}
