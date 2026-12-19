// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The non-blocking release of step tl4 (design/014, "Release, fold and
//! reuse", I4 to I6, and the testing plan's items "GPU, release and
//! reuse (tl4)" and "GPU, drop and compaction (tl4)"), as cases of the GPU
//! harness (`harness`, described in `gpu.rs`): each in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - Release and reuse, on the Glyph and Line scenes: a frame F naming a
//!   raster R rendered in place and not waited for; R released; a solid
//!   rectangle where R was not queued, taking R's header slot; a frame G
//!   naming it rendered (at another surface size, so that F's target
//!   buffer keeps F's pixels); F's pixels are `cpu`'s F and G's `cpu`'s
//!   G. Whether F still ran at the release is recorded through
//!   `InPlace::is_complete`; the case fails if it never did.
//! - A release after a frame not waited for makes no `Tally` wait (so no
//!   blocking wait), for a raster the frame's own flush wrote and for one
//!   learned before it.
//! - A queued fill released after a frame not waited for is dropped: no
//!   `Tally` wait, no command buffer with a value (the next render's
//!   value is the frame's next), `queued_fills()` one less, the other
//!   queued fills still queued, its slot the next fill's, and every other
//!   raster's value `cpu`'s; the pool equals the model's with the slots
//!   as dropped and reused.
//! - A raster released unlearned and still pending when a compacting
//!   flush is encoded: the held rasters' values are `cpu`'s afterwards,
//!   the pool's ends are the held rasters' sizes, and a later release
//!   that leaves the holes at the live size does not compact (it would,
//!   had the pending raster been folded after the compaction).
//! - `raster_value` after `wait_until(ready_at(R))`, with a later flush in
//!   flight that does not grow the pool, does not wait for that flush.
//! - The replacement of `gpu_batch`'s `after_frame_second_release`
//!   (D-71): a queued fill of a second batch released after a frame
//!   carrying the first is dropped; `queued_fills()` is the second batch
//!   less one, and after a flush the pool is the model's of the first
//!   batch and the second without that fill.
//!
//! The cases that the renderer before tl4 fails are ignored `tl4`; the
//! builder of tl4 removes the attribute. `gpu_batch`'s
//! `after_frame_second_release` is deleted by the builder once
//! `second_batch_release_drops_the_fill` passes; `gpu_timeline`'s
//! `raster_value_after_a_later_flush` stays where it is.
//!
//! Where design/014 is silent, a `READING` comment says how it is read.

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A few small fills, or the Glyph scene, on a few renderers.
const SMALL: Duration = Duration::from_secs(5 * 60);
/// The Line scene, rendered several times under shader validation, and
/// `cpu`'s renders of it.
const LINE: Duration = Duration::from_secs(15 * 60);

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

/// Release and reuse on the Glyph scene: F's and G's pixels are `cpu`'s,
/// N takes R's header slot, and F was in flight at a release at least
/// once.
#[test]
fn release_and_reuse_glyph() {
    run_in_child("release/reuse_glyph", SMALL);
}

/// Release and reuse on the Line scene, whose frame is long enough that
/// F is likely in flight at the release.
#[test]
fn release_and_reuse_line() {
    run_in_child("release/reuse_line", LINE);
}

/// A release after a frame not waited for makes no `Tally` wait (I4).
#[test]
#[ignore = "tl4"]
fn release_after_an_unwaited_frame_makes_no_wait() {
    run_in_child("release/no_wait", SMALL);
}

/// A queued fill released after a frame not waited for is dropped (Q1
/// (b)): nothing committed, no wait, its slot the next fill's.
#[test]
#[ignore = "tl4"]
fn queued_fill_released_after_an_unwaited_frame_is_dropped() {
    run_in_child("release/drop_queued", SMALL);
}

/// A release pending when a compacting flush is encoded is settled first
/// (Q2 (a)): values `cpu`'s, the pool's ends and compactions as the sizes
/// give them.
#[test]
fn release_pending_at_a_compaction_is_settled_first() {
    run_in_child("release/pending_compaction", SMALL);
}

/// After `wait_until(ready_at(R))`, `raster_value(R)` makes no blocking
/// wait though a later flush (no growth, no compaction) is in flight.
#[test]
#[ignore = "tl4"]
fn raster_value_does_not_wait_for_a_later_flush() {
    run_in_child("release/later_flush", SMALL);
}

/// The replacement of `gpu_batch`'s `after_frame_second_release`
/// (`after_frame_second_batch(true)`): the queued fill released is
/// dropped; the queue is the second batch less one; after a flush the
/// pool is the model's of the first batch and the second without it.
#[test]
#[ignore = "tl4"]
fn second_batch_release_drops_the_fill() {
    run_in_child("release/second_batch", SMALL);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use objc2::rc::autoreleasepool;
    use spinext_core::layout::{PoolState, Segment as LayoutSegment};
    use spinext_core::{
        Color, Error, FillRule, Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target,
        TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, tally};
    use spinext_metal::model::batch::{FillSegments, batch_tables, rasterize_batch};
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::model::rasterize;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_metal::renderer::{InPlace, MetalRenderer};
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::scene::FillId;

    use super::common::{Case, multiapp_cases, sequence_fills};
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{
        S, assert_buffers_equal, fill, instance, overlap, pool_buffers, rect, triangle,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "release/reuse_glyph" => release_and_reuse("Glyph", 8),
            "release/reuse_line" => release_and_reuse("Line", 3),
            "release/no_wait" => no_wait(),
            "release/drop_queued" => drop_queued(),
            "release/pending_compaction" => pending_compaction(),
            "release/later_flush" => later_flush(),
            "release/second_batch" => second_batch(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    const T16: TileSize = TileSize::T16;
    const BACKGROUND: Color = Color::new(10, 10, 10, 255);
    /// The colour of an instance a case adds to a scene's frame.
    const ADDED: Color = Color::new(230, 40, 160, 255);

    fn fresh() -> MetalRenderer {
        let r = MetalRenderer::new().expect("a Metal device");
        assert_eq!(r.queued_fills(), 0, "a fresh renderer queues nothing");
        r
    }

    // ---------------------------------------------------------- helpers

    /// The multi-app scene whose case name contains `name` ("Glyph",
    /// "Line"), windows not rounded.
    fn scene(name: &str) -> Case {
        multiapp_cases(None)
            .into_iter()
            .find(|c| c.name.contains(name))
            .unwrap_or_else(|| panic!("the {name} scene"))
    }

    /// The prepared fills of `sequence`, by id.
    fn prepared(sequence: &Sequence) -> BTreeMap<FillId, PreparedFill> {
        sequence_fills(sequence)
            .into_iter()
            .map(|(id, fill)| (id, spinext_core::prepare(&fill).expect("a valid fill")))
            .collect()
    }

    /// Queues every fill of `fills` on `r` in one call; the ids by fill.
    fn rasterize_all(
        r: &mut dyn Renderer,
        fills: &BTreeMap<FillId, PreparedFill>,
    ) -> BTreeMap<FillId, RasterId> {
        let list: Vec<PreparedFill> = fills.values().cloned().collect();
        let ids = r.rasterize_all(&list).expect("the fills rasterize");
        fills.keys().copied().zip(ids).collect()
    }

    /// One `rasterize` per fill on `r`, in order.
    fn one_at_a_time(r: &mut dyn Renderer, fills: &[PreparedFill]) -> Vec<RasterId> {
        fills
            .iter()
            .enumerate()
            .map(|(k, f)| {
                r.rasterize(f)
                    .unwrap_or_else(|e| panic!("{}: rasterize of fill {k}: {e}", r.name()))
            })
            .collect()
    }

    /// `frame` at surface `size`, with an instance of `extra` on top, the
    /// whole surface damaged.
    fn with_extra(frame: &Frame, extra: RasterId, size: SurfaceSize) -> Frame {
        let mut f = frame.clone();
        f.size = size;
        f.instances.push(instance(extra, 0, 0, ADDED, 0));
        f.damage = vec![Rect::of_surface(size)];
        f
    }

    /// A frame of `size` with one instance of each of `ids` at its own
    /// place, colours cycling, the whole surface damaged.
    fn frame_of(ids: &[RasterId], size: SurfaceSize) -> Frame {
        const COLORS: [Color; 3] = [
            Color::new(200, 0, 0, 200),
            Color::new(0, 180, 0, 255),
            Color::new(0, 0, 255, 255),
        ];
        let mut f = Frame::new(size, BACKGROUND);
        f.instances = ids
            .iter()
            .enumerate()
            .map(|(k, &id)| instance(id, 0, 0, COLORS[k % 3], 0))
            .collect();
        f.damage = vec![Rect::of_surface(size)];
        f
    }

    /// `cpu`'s render of `frame` at T16 into a fresh target.
    fn cpu_target(cpu: &mut CpuRenderer, frame: &Frame) -> Target {
        let mut t = Target::new(frame.size);
        cpu.render(frame, T16, &mut t).expect("cpu render");
        t
    }

    /// `token`'s pixels equal `want`.
    #[track_caller]
    fn assert_pixels(what: &str, token: &InPlace, want: &Target) {
        let got = Target::from_bytes(token.size(), token.pixels());
        let cmp = compare_exact(&got, want);
        assert!(cmp.equal(), "{what}: differs from cpu: {cmp}");
    }

    /// Requires `r`'s raster `a[k]` to have `cpu`'s value of `b[k]`, for
    /// each k in `which`.
    #[track_caller]
    fn assert_values_cpu(
        what: &str,
        r: &mut MetalRenderer,
        a: &[RasterId],
        cpu: &mut CpuRenderer,
        b: &[RasterId],
        which: impl IntoIterator<Item = usize>,
    ) {
        for k in which {
            let got = r
                .raster_value(a[k])
                .unwrap_or_else(|e| panic!("{what}: raster_value of fill {k}: {e}"));
            let want = cpu.raster_value(b[k]).expect("cpu raster value");
            assert!(got == want, "{what}: fill {k}: value differs from cpu's");
        }
    }

    /// `r.raster_value(id)` is `UnknownRaster` naming `id`.
    #[track_caller]
    fn assert_unknown(what: &str, r: &mut MetalRenderer, id: RasterId) {
        assert_eq!(
            r.raster_value(id).err(),
            Some(Error::UnknownRaster {
                raster: id,
                instance: None
            }),
            "{what}: {id:?} released"
        );
    }

    /// The `Tally` waits `f` counts.
    fn waits_of(f: impl FnOnce()) -> u64 {
        let start = tally();
        f();
        tally().since(start).waits
    }

    /// The pixel box (x0, y0, x1, y1) of `f`'s segments, rounded out.
    fn pixel_box(f: &PreparedFill) -> (i32, i32, i32, i32) {
        let xs = f.segments.iter().flat_map(|s| [s.x0, s.x1]);
        let ys = f.segments.iter().flat_map(|s| [s.y0, s.y1]);
        (
            xs.clone().min().expect("a segment").div_euclid(S),
            ys.clone().min().expect("a segment").div_euclid(S),
            xs.max().expect("a segment").div_euclid(S) + 1,
            ys.max().expect("a segment").div_euclid(S) + 1,
        )
    }

    /// A 16 × 16 solid rectangle in a corner of `size` that does not meet
    /// `avoid`, a pixel box.
    fn solid_away_from(avoid: (i32, i32, i32, i32), size: SurfaceSize) -> PreparedFill {
        let (w, h) = (size.width as i32, size.height as i32);
        let corners = [(4, 4), (w - 20, 4), (4, h - 20), (w - 20, h - 20)];
        let (x, y) = corners
            .into_iter()
            .find(|&(x, y)| x + 16 <= avoid.0 || avoid.2 <= x || y + 16 <= avoid.1 || avoid.3 <= y)
            .unwrap_or_else(|| panic!("no corner of {size:?} away from {avoid:?}"));
        fill(rect(x, y, x + 16, y + 16), FillRule::NonZero)
    }

    /// A fill's segments and rule as the model takes them.
    struct Queued {
        segments: Vec<LayoutSegment>,
        rule: u32,
    }

    fn queued(fills: &[PreparedFill]) -> Vec<Queued> {
        fills
            .iter()
            .map(|f| Queued {
                segments: rasterize::segments_of(f),
                rule: rasterize::rule_word(f.rule),
            })
            .collect()
    }

    /// The model's pool after `batches`, in order, each fill with the
    /// header slot given beside it.
    fn model_pool(batches: &[(&[PreparedFill], &[u32])]) -> PoolBuffers {
        let mut pool = PoolBuffers::default();
        for (fills, slots) in batches {
            assert_eq!(fills.len(), slots.len());
            let q = queued(fills);
            let segs: Vec<FillSegments<'_>> = q
                .iter()
                .zip(slots.iter())
                .map(|(q, &header)| FillSegments {
                    segments: &q.segments,
                    rule: q.rule,
                    header,
                })
                .collect();
            rasterize_batch(&segs, &mut pool);
        }
        pool
    }

    /// Each fill's size in the pool: (entries, row words).
    fn pool_sizes(fills: &[PreparedFill]) -> Vec<(u32, u32)> {
        fills
            .iter()
            .map(|f| {
                let q = queued(std::slice::from_ref(f));
                let entries = rasterize::rasterize(&q[0].segments, q[0].rule)
                    .0
                    .entries
                    .len() as u32;
                let row_words = batch_tables(&[FillSegments {
                    segments: &q[0].segments,
                    rule: q[0].rule,
                    header: 0,
                }])
                .row_words;
                (entries, row_words)
            })
            .collect()
    }

    /// The sum of `sizes` as pool ends.
    fn ends(sizes: &[(u32, u32)]) -> PoolState {
        let mut s = PoolState::default();
        for &(e, w) in sizes {
            s.entry_end += e;
            s.row_end += w;
        }
        s
    }

    /// Entries plus row words: the size the pool's threshold counts.
    fn words((e, w): (u32, u32)) -> u64 {
        u64::from(e) + u64::from(w)
    }

    /// 400 rectangles on a 256 × 512 surface; with `smaller`, each a
    /// little smaller and moved right by one pixel (as `gpu_batch.rs`).
    fn rectangles(smaller: bool) -> Vec<PreparedFill> {
        (0..400)
            .map(|k| {
                let (x, y) = (k % 20 * 12, k / 20 * 24);
                if smaller {
                    fill(
                        rect(x + 1, y, x + 3 + k % 5, y + 4 + k % 9),
                        FillRule::NonZero,
                    )
                } else {
                    fill(rect(x, y, x + 3 + k % 7, y + 5 + k % 11), FillRule::NonZero)
                }
            })
            .collect()
    }

    // ------------------------------------------------- release and reuse

    /// The testing plan's "GPU, release and reuse (tl4)" on the scene
    /// `name`, `reps` times on one renderer: R, a copy of the scene's
    /// first fill under a new id, flushed and learned; F, the scene's
    /// first frame with R on top, rendered in place and not waited for;
    /// R released (it folds at once, being learned, so its slot is free);
    /// N, a solid rectangle where R is not, queued (taking R's slot); G,
    /// the frame with N on top in place of R, rendered in place at a
    /// surface 16 pixels wider, so that F's target buffer is not G's and
    /// keeps F's pixels. Then F's pixels must be `cpu`'s F (a reuse of
    /// R's slot or bytes before F ran changes them) and G's `cpu`'s G.
    /// N is released at the end of each repetition, so the next R takes
    /// the same slot again; the pool's headers then end one past the
    /// scene's, which they do only if every N took R's slot.
    ///
    /// READING: R is flushed and learned before F, so that its release
    /// folds at once and N takes its slot, as the testing plan's "so that
    /// its slot is R's" needs; a raster released unlearned is pending and
    /// its slot not free (the drop and compaction cases cover that).
    fn release_and_reuse(name: &str, reps: usize) {
        let case = scene(name);
        let fills = prepared(&case.sequence);
        let size = case.sequence.initial.frame.size;
        let wider = SurfaceSize::new(size.width + 16, size.height);
        let mut r = fresh();
        let mut cpu = CpuRenderer::new();
        let ids = rasterize_all(&mut r, &fills);
        let cpu_ids = rasterize_all(&mut cpu, &fills);
        let base = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        let cpu_base = case
            .sequence
            .initial
            .to_frame(&cpu_ids)
            .expect("every fill held");
        r.flush();
        let r_fill = fills.values().next().expect("a fill").clone();
        let n_fill = solid_away_from(pixel_box(&r_fill), size);
        let mut running = 0;
        for rep in 0..reps {
            let what = format!("{} at T16, repetition {rep}", case.name);
            let raster = r.rasterize(&r_fill).expect("rasterize R");
            let cpu_raster = cpu.rasterize(&r_fill).expect("cpu rasterize R");
            r.flush();
            let f = with_extra(&base, raster, size);
            let token_f = r
                .render_in_place(&f, T16, &f.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: F: {e}"));
            let in_flight = !token_f.is_complete();
            running += usize::from(in_flight);
            r.release(raster)
                .unwrap_or_else(|e| panic!("{what}: release of R: {e}"));
            let want_f = cpu_target(&mut cpu, &with_extra(&cpu_base, cpu_raster, size));
            cpu.release(cpu_raster).expect("cpu release");
            let n = r.rasterize(&n_fill).expect("rasterize N");
            let cpu_n = cpu.rasterize(&n_fill).expect("cpu rasterize N");
            let g = with_extra(&base, n, wider);
            let token_g = r
                .render_in_place(&g, T16, &g.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: G: {e}"));
            let want_g = cpu_target(&mut cpu, &with_extra(&cpu_base, cpu_n, wider));
            assert_pixels(&format!("{what}, F"), &token_f, &want_f);
            assert_pixels(&format!("{what}, G"), &token_g, &want_g);
            r.release(n)
                .unwrap_or_else(|e| panic!("{what}: release of N: {e}"));
            cpu.release(cpu_n).expect("cpu release");
            println!("{what}: F in flight at R's release: {in_flight}");
        }
        let headers = r.pool().headers.len();
        assert_eq!(
            headers,
            fills.len() + 1,
            "{}: header slots used: every R and N should have taken the one slot past the \
             scene's",
            case.name
        );
        println!(
            "{}: F in flight at the release in {running} of {reps} repetitions",
            case.name
        );
        assert!(
            running > 0,
            "{}: F was complete at every release ({reps} repetitions): the case shows nothing",
            case.name
        );
    }

    // ------------------------------------------------------ no wait (I4)

    /// Repetitions of [`no_wait`].
    const NO_WAIT_REPS: usize = 6;

    /// The Glyph scene's fills flushed; then, each repetition, X queued
    /// and Y flushed and learned, a frame naming the scene, X and Y
    /// rendered in place (X's flush joined) and not waited for, then X
    /// (written by the frame's own flush, unlearned) and Y (learned)
    /// released: each release counts no `Tally` wait, so makes no
    /// blocking wait. The case fails if the frame was complete at every
    /// release.
    fn no_wait() {
        let case = scene("Glyph");
        let fills = prepared(&case.sequence);
        let size = case.sequence.initial.frame.size;
        let mut r = fresh();
        let ids = rasterize_all(&mut r, &fills);
        let base = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        r.flush();
        let x_fill = triangle();
        let y_fill = overlap();
        let mut running = 0;
        for rep in 0..NO_WAIT_REPS {
            let what = format!("{} at T16, repetition {rep}", case.name);
            let y = r.rasterize(&y_fill).expect("rasterize Y");
            r.flush();
            let x = r.rasterize(&x_fill).expect("rasterize X");
            let mut f = with_extra(&base, x, size);
            f.instances.push(instance(y, 0, 0, ADDED, 0));
            let token = r
                .render_in_place(&f, T16, &f.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: render: {e}"));
            let in_flight = !token.is_complete();
            running += usize::from(in_flight);
            let x_waits = waits_of(|| r.release(x).expect("release X"));
            let y_waits = waits_of(|| r.release(y).expect("release Y"));
            println!(
                "{what}: frame in flight {in_flight}; Tally waits of release: X {x_waits}, \
                 Y {y_waits}"
            );
            assert_eq!(
                (x_waits, y_waits),
                (0, 0),
                "{what}: a release made Tally waits (X, written by the frame; Y, learned)"
            );
            token.wait();
        }
        assert!(
            running > 0,
            "the frame was complete at every release ({NO_WAIT_REPS} repetitions)"
        );
    }

    // ----------------------------------------------------- drop (Q1 (b))

    /// The 400 rectangles rasterized and carried by a frame rendered in
    /// place and not waited for; then A, B and C queued, and B released:
    /// no `Tally` wait; `queued_fills()` 2; A and C still queued
    /// (`ready_at` `None`); B unknown. D queued takes B's slot: the next
    /// render's value is the frame's next (so no command buffer with a
    /// value was committed between), and after it the pool is the
    /// model's of the rectangles at slots 0 to 399 and of A, C and D (in
    /// queue order) at slots 400, 402 and 401. Every raster's value but
    /// B's is `cpu`'s.
    fn drop_queued() {
        let what = "B, a queued fill, released after a frame not waited for";
        let size = SurfaceSize::new(256, 512);
        let first = rectangles(false);
        let more = [
            fill(rect(250, 10, 254, 20), FillRule::NonZero),
            triangle(),
            overlap(),
        ];
        let d_fill = fill(rect(250, 30, 253, 41), FillRule::EvenOdd);
        let mut r = fresh();
        let mut cpu = CpuRenderer::new();
        let ids = r.rasterize_all(&first).expect("rasterize_all");
        let cpu_ids = one_at_a_time(&mut cpu, &first);
        let token = r
            .render_in_place(&frame_of(&ids, size), T16, &[Rect::of_surface(size)])
            .expect("render_in_place");
        assert_eq!(r.queued_fills(), 0, "{what}: the frame took the queue");
        let abc = one_at_a_time(&mut r, &more);
        let cpu_abc = one_at_a_time(&mut cpu, &more);
        assert_eq!(r.queued_fills(), 3, "{what}: A, B, C queued");
        let in_flight = !token.is_complete();
        let waits = waits_of(|| r.release(abc[1]).expect("release B"));
        cpu.release(cpu_abc[1]).expect("cpu release");
        println!("{what}: frame in flight at the release {in_flight}; Tally waits {waits}");
        assert_eq!(waits, 0, "{what}: the release made Tally waits");
        assert_eq!(r.queued_fills(), 2, "{what}: B dropped from the queue");
        assert_eq!(
            (r.ready_at(abc[0]), r.ready_at(abc[2])),
            (Ok(None), Ok(None)),
            "{what}: A and C still queued (nothing flushed)"
        );
        assert!(r.ready_at(abc[1]).is_err(), "{what}: B unknown");
        let d = r.rasterize(&d_fill).expect("rasterize D");
        let cpu_d = cpu.rasterize(&d_fill).expect("cpu rasterize D");
        let live = [abc[0], abc[2], d];
        let cpu_live = [cpu_abc[0], cpu_abc[2], cpu_d];
        let next = r
            .render_in_place(&frame_of(&live, size), T16, &[Rect::of_surface(size)])
            .expect("render_in_place");
        assert_eq!(
            next.value(),
            token.value().next(),
            "{what}: a command buffer with a value was committed between the frame and the next"
        );
        assert_eq!(r.queued_fills(), 0, "{what}: the next frame took the queue");
        next.wait();
        assert_values_cpu(what, &mut r, &ids, &mut cpu, &cpu_ids, 0..first.len());
        assert_values_cpu(what, &mut r, &live, &mut cpu, &cpu_live, 0..3);
        assert_unknown(what, &mut r, abc[1]);
        let n = first.len() as u32;
        let rest = [more[0].clone(), more[2].clone(), d_fill];
        let slots: Vec<u32> = (0..n).collect();
        let want = model_pool(&[(&first, &slots), (&rest, &[n, n + 2, n + 1])]);
        let got = r.pool();
        assert_eq!(
            got.headers.len(),
            first.len() + 3,
            "{what}: D took B's slot"
        );
        assert_buffers_equal(what, &pool_buffers(&got), &pool_buffers(&want));
        token.wait();
    }

    // ------------------------------------------- pending at a compaction

    /// Repetitions of [`pending_compaction`], each on a fresh renderer.
    const PENDING_REPS: usize = 4;

    /// The surface of [`pending_compaction`]'s frame, large so that the
    /// frame is likely still running at the releases after it.
    const BIG: SurfaceSize = SurfaceSize::new(2048, 2048);

    /// X (large) and S1 (small) flushed and learned; D queued and carried
    /// by a frame F (D's ready-at F's value), rendered in place over a
    /// large surface with X in many places and not waited for; D released
    /// (unlearned while F runs: pending), then X (learned: folds, the
    /// holes now exceed the live size, a compaction due); E, of S1's size,
    /// queued and flushed by `flush()`, whose flush compacts. Afterwards:
    /// one compaction; the pool's ends are S1's and E's sizes (D's and
    /// X's bytes gone); S1's and E's values `cpu`'s; then S1 released and
    /// flushed: the holes (S1) do not exceed the live size (E), so no
    /// second compaction. Had D been folded after the compaction (the
    /// model of tl1's reading), the holes would be D plus S1 and a second
    /// compaction would run.
    ///
    /// READING: "the pool's accounting as the model's" is checked through
    /// what the hooks show of it (the ends after a compaction, the
    /// compaction count) against the sizes the model's rasterize gives;
    /// no hook shows live, holes or the pending list (reported).
    fn pending_compaction() {
        let x_fill = fill(rect(0, 0, 160, 160), FillRule::NonZero);
        let s1_fill = fill(rect(300, 10, 306, 16), FillRule::NonZero);
        let d_fill = fill(rect(320, 10, 324, 14), FillRule::NonZero);
        let e_fill = fill(rect(340, 10, 346, 16), FillRule::NonZero);
        let sizes = pool_sizes(&[
            x_fill.clone(),
            s1_fill.clone(),
            d_fill.clone(),
            e_fill.clone(),
        ]);
        let [x_size, s1_size, d_size, e_size] = [sizes[0], sizes[1], sizes[2], sizes[3]];
        // The premises: X's fold alone passes the threshold over S1; E is
        // S1's size; D is not empty.
        assert!(words(x_size) > words(s1_size), "sizes {sizes:?}");
        assert_eq!(s1_size, e_size, "sizes {sizes:?}");
        assert!(words(d_size) > 0, "sizes {sizes:?}");
        let mut running = 0;
        for rep in 0..PENDING_REPS {
            let what = format!("D pending at a compaction, repetition {rep}");
            let mut r = fresh();
            let mut cpu = CpuRenderer::new();
            let x = r.rasterize(&x_fill).expect("rasterize X");
            let s1 = r.rasterize(&s1_fill).expect("rasterize S1");
            let cpu_s1 = {
                cpu.rasterize(&x_fill).expect("cpu rasterize X");
                cpu.rasterize(&s1_fill).expect("cpu rasterize S1")
            };
            r.flush();
            let d = r.rasterize(&d_fill).expect("rasterize D");
            let mut f = Frame::new(BIG, BACKGROUND);
            for layer in 0..4 {
                for k in 0..144 {
                    let (dx, dy) = (k % 12 * 170 + layer * 7, k / 12 * 170 + layer * 5);
                    f.instances.push(instance(x, dx, dy, ADDED, 0));
                }
            }
            f.instances.push(instance(s1, 0, 0, ADDED, 0));
            f.instances.push(instance(d, 0, 0, ADDED, 0));
            f.damage = vec![Rect::of_surface(BIG)];
            let token = r
                .render_in_place(&f, T16, &f.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: F: {e}"));
            let in_flight = !token.is_complete();
            running += usize::from(in_flight);
            r.release(d).expect("release D");
            r.release(x).expect("release X");
            assert_eq!(r.pool_log().compactions, 0, "{what}: compacted early");
            let e = r.rasterize(&e_fill).expect("rasterize E");
            let cpu_e = cpu.rasterize(&e_fill).expect("cpu rasterize E");
            r.flush();
            assert_eq!(r.pool_log().compactions, 1, "{what}: the flush compacts");
            assert_eq!(
                r.pool().state,
                ends(&[s1_size, e_size]),
                "{what}: the pool's ends after the compaction are S1's and E's sizes"
            );
            assert_values_cpu(&what, &mut r, &[s1, e], &mut cpu, &[cpu_s1, cpu_e], 0..2);
            assert_unknown(&what, &mut r, d);
            assert_unknown(&what, &mut r, x);
            r.release(s1).expect("release S1");
            r.flush();
            assert_eq!(
                r.pool_log().compactions,
                1,
                "{what}: holes S1 against live E: no second compaction (D folded after the \
                 compaction would make one)"
            );
            assert_values_cpu(&what, &mut r, &[e], &mut cpu, &[cpu_e], 0..1);
            token.wait();
            println!("{what}: F in flight at D's release {in_flight}");
        }
        assert!(
            running > 0,
            "F was complete at D's release in every repetition ({PENDING_REPS}): D was never \
             pending"
        );
    }

    // ------------------------------------------- raster_value, later flush

    /// Repetitions of [`later_flush`], each on a fresh renderer.
    const LATER_REPS: usize = 4;

    /// R flushed and learned on a renderer whose pool is forced large
    /// enough for the Glyph scene's fills; the scene's fills then queued
    /// and flushed by `flush_no_wait` (value w, no growth); then
    /// `wait_until(ready_at(R))` and `raster_value(R)`. Completed is read
    /// before and after: the case fails if `raster_value` returned only
    /// once w completed though it was in flight at its entry, and if w
    /// was never in flight at the entry (so that it cannot pass
    /// vacuously). R's value is `cpu`'s.
    fn later_flush() {
        let case = scene("Glyph");
        let fills = prepared(&case.sequence);
        let list: Vec<PreparedFill> = fills.values().cloned().collect();
        let total = ends(&pool_sizes(&list));
        let r_fill = triangle();
        let mut cpu = CpuRenderer::new();
        let cpu_r = cpu.rasterize(&r_fill).expect("cpu rasterize");
        let (mut seen, mut blocked) = (0, 0);
        for rep in 0..LATER_REPS {
            let what = format!("{}, a later flush in flight, repetition {rep}", case.name);
            let mut r = fresh();
            r.force_pool_capacity(2 * total.entry_end + 4096, 2 * total.row_end + 4096);
            let raster = r.rasterize(&r_fill).expect("rasterize R");
            r.flush();
            let v1 = r.ready_at(raster).expect("held").expect("flushed");
            let grows = r.pool_log().grows;
            let ids = r.rasterize_all(&list).expect("rasterize_all");
            r.flush_no_wait();
            let w = r.ready_at(ids[0]).expect("held").expect("flushed");
            assert_eq!(
                r.pool_log().grows,
                grows,
                "{what}: the later flush grew the pool"
            );
            assert_eq!(r.pool_log().compactions, 0, "{what}: compacted");
            let ra = r.ready_at(raster).expect("held").expect("flushed");
            assert_eq!(ra, v1, "{what}: R's ready-at kept");
            assert!(
                ra < w,
                "{what}: R's ready-at {ra:?}, the later flush's {w:?}"
            );
            r.wait_until(ra);
            let c0 = r.completed();
            let start = tally();
            let got = r.raster_value(raster).expect("raster_value");
            let waits = tally().since(start).waits;
            let c1 = r.completed();
            assert!(
                got == cpu.raster_value(cpu_r).expect("cpu value"),
                "{what}: R's value differs from cpu's"
            );
            let in_flight = c0 < w;
            seen += usize::from(in_flight);
            blocked += usize::from(in_flight && c1 >= w);
            println!(
                "{what}: ready_at(R) {ra:?}, later flush {w:?}; completed at raster_value's \
                 entry {c0:?}, after {c1:?}; Tally waits {waits}"
            );
            r.wait_until(w);
        }
        println!(
            "raster_value with a later flush: in flight at entry in {seen} of {LATER_REPS}, \
             waited for in {blocked}"
        );
        assert_eq!(
            blocked, 0,
            "after wait_until(ready_at(R)), raster_value(R) waited for a later flush in flight \
             in {blocked} of {LATER_REPS} repetitions"
        );
        assert!(
            seen > 0,
            "the later flush was complete at raster_value's entry in every repetition"
        );
    }

    // ---------------------------------- gpu_batch's second batch, restated

    /// `gpu_batch`'s `after_frame_second_batch(true)` with the drop of
    /// D-71: 400 rectangles carried by a frame in place not waited for;
    /// 400 more queued; fill 7 of the second batch (k = 407) released: no
    /// `Tally` wait, `queued_fills()` 399; after `flush()`, every raster
    /// but k is `cpu`'s and the pool is the model's of the first batch at
    /// slots 0 to 399 and the second without fill 7 at slots 400 to 799
    /// but 407 (whose header is unspecified in both).
    fn second_batch() {
        let what = "a queued fill of a second batch released after a frame";
        let size = SurfaceSize::new(256, 512);
        let first = rectangles(false);
        let second = rectangles(true);
        let mut r = fresh();
        let mut cpu = CpuRenderer::new();
        let mut ids = r.rasterize_all(&first).expect("rasterize_all of the first");
        let mut cpu_ids = one_at_a_time(&mut cpu, &first);
        let token = r
            .render_in_place(&frame_of(&ids, size), T16, &[Rect::of_surface(size)])
            .expect("render_in_place");
        assert_eq!(r.queued_fills(), 0, "{what}: the frame took the queue");
        ids.extend(
            r.rasterize_all(&second)
                .expect("rasterize_all of the second"),
        );
        cpu_ids.extend(one_at_a_time(&mut cpu, &second));
        let k = first.len() + 7;
        let waits = waits_of(|| r.release(ids[k]).expect("release"));
        cpu.release(cpu_ids[k]).expect("cpu release");
        assert_eq!(waits, 0, "{what}: the release made Tally waits");
        assert_eq!(
            r.queued_fills() as usize,
            second.len() - 1,
            "{what}: the second batch less the fill released"
        );
        r.flush();
        assert_eq!(r.queued_fills(), 0, "{what}: flushed");
        let live: Vec<usize> = (0..ids.len()).filter(|&n| n != k).collect();
        assert_values_cpu(what, &mut r, &ids, &mut cpu, &cpu_ids, live);
        assert_unknown(what, &mut r, ids[k]);
        let n = first.len() as u32;
        let first_slots: Vec<u32> = (0..n).collect();
        let mut rest = second.clone();
        rest.remove(7);
        let rest_slots: Vec<u32> = (n..2 * n).filter(|&s| s != k as u32).collect();
        let mut want = model_pool(&[(&first, &first_slots), (&rest, &rest_slots)]);
        let mut got = r.pool();
        // A released slot's header is unspecified.
        if let Some(h) = got.headers.get_mut(k) {
            *h = Default::default();
        }
        if let Some(h) = want.headers.get_mut(k) {
            *h = Default::default();
        }
        assert_buffers_equal(what, &pool_buffers(&got), &pool_buffers(&want));
        token.wait();
    }
}
