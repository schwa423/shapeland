// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second staging set of step tl5 (design/014, "The second staging
//! set", I7, Q3 (a), and the testing plan's item "GPU, staging (tl5)"),
//! as cases of the GPU harness (`harness`, described in `gpu.rs`): each
//! in a child process under API and shader validation, killed at its
//! timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and
//! otherwise printing a skip line and passing.
//!
//! The rule: a flush writes its tables into the first free staging set
//! by index; if both sets are busy it waits for the older, one counted
//! wait; the second set's buffers are created or grown only when it is
//! used.
//!
//! Every case keeps a frame F long on the GPU (a 2048 × 2048 surface
//! naming a large raster X several hundred times) so that F is still
//! running when the next flush is made; each case counts over its
//! repetitions how often F was seen running there and fails if never,
//! so that it cannot pass vacuously.
//!
//! - Queued fills after an unwaited flushing frame make no wait: F
//!   carries batch A and is not waited for; batch B is queued and a
//!   frame G carrying it is rendered in place: G's frame log shows no
//!   blocking wait; every raster's value and G's pixels are `cpu`'s.
//! - Three batches with no waits between them: F carries A; B is flushed
//!   by `flush_no_wait` (no `Tally` wait); C is carried by G. Both sets
//!   are busy at G's flush exactly when F's value is not complete (set 0
//!   is busy until F, set 1 until B's flush, which is later), read by
//!   `completed()` just before G. G's log shows no blocking wait when F
//!   was complete, at most one when it was not, and one at least once
//!   over the repetitions. Every raster's value and G's pixels are `cpu`'s.
//! - First free by index: a flush waited for (`wait_until` of its value)
//!   before the next leaves set 0 free, so a second and a third flush of
//!   the same size create no buffer (alternating sets would create set
//!   1's on the second).
//! - The second set grown only when used: frames rendered with `render`
//!   (waited for), each carrying a new batch of one size, create no
//!   buffer after the first.
//! - Release and staging together: F carries A; batch B is queued while
//!   F runs, so that its flush takes set 1; a fill of B released before
//!   that flush is dropped (no `Tally` wait); G carries the rest; the
//!   pool is the model's of X and A and of B without the fill, which so
//!   never reached the GPU.
//!
//! The cases that the renderer before tl5 fails are ignored `tl5`; the
//! builder of tl5 removes the attribute. Where design/014 is silent, a
//! `READING` comment says how it is read.

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A few hundred small fills and the long frame, a few repetitions.
const SMALL: Duration = Duration::from_secs(5 * 60);
/// Three batches and the long frame, a few repetitions.
const THREE: Duration = Duration::from_secs(10 * 60);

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

/// Fills queued while a frame carrying a flush still runs are flushed by
/// the next frame without a wait (into set 1).
///
/// Fails before tl5: the next frame's flush waits for every earlier
/// flush, so G's log shows a blocking wait when F was running.
#[test]
#[ignore = "tl5"]
fn queued_fills_after_an_unwaited_flushing_frame_make_no_wait() {
    run_in_child("staging/no_wait", SMALL);
}

/// Three batches with no waits between them: a wait only where both
/// sets were busy, and exactly one there; every value `cpu`'s.
///
/// Fails before tl5: the second batch's `flush_no_wait` waits for F's
/// flush (one `Tally` wait).
#[test]
#[ignore = "tl5"]
fn three_batches_wait_only_when_both_sets_are_busy() {
    run_in_child("staging/three_batches", THREE);
}

/// A flush after the previous one completed takes set 0 again and
/// creates no buffer.
#[test]
fn a_flush_after_a_completed_one_takes_set_0_again() {
    run_in_child("staging/first_free", SMALL);
}

/// Frames waited for one by one, each carrying a batch of one size,
/// create no buffer after the first: set 1 is never grown.
#[test]
fn a_run_that_never_flushes_while_one_is_in_flight_grows_no_second_set() {
    run_in_child("staging/never_in_flight", SMALL);
}

/// A fill queued for the second set and released before its flush is
/// dropped; the pool is the model's without it.
#[test]
fn a_fill_released_before_its_flush_into_set_1_is_dropped() {
    run_in_child("staging/release", SMALL);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::layout::Segment as LayoutSegment;
    use spinext_core::{
        Color, Error, FillRule, Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target,
        TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, tally};
    use spinext_metal::model::batch::{FillSegments, rasterize_batch};
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::model::rasterize;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_metal::renderer::{InPlace, MetalRenderer};
    use spinext_testkit::compare::compare_exact;

    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{assert_buffers_equal, fill, instance, pool_buffers, rect};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "staging/no_wait" => no_wait(),
            "staging/three_batches" => three_batches(),
            "staging/first_free" => first_free(),
            "staging/never_in_flight" => never_in_flight(),
            "staging/release" => release(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    const T16: TileSize = TileSize::T16;
    const BACKGROUND: Color = Color::new(10, 10, 10, 255);
    /// The colour of X's instances in F.
    const ADDED: Color = Color::new(230, 40, 160, 255);
    /// F's surface, large so that F is likely still running at the next
    /// flush.
    const BIG: SurfaceSize = SurfaceSize::new(2048, 2048);
    /// The surface of the batches' frames.
    const SIZE: SurfaceSize = SurfaceSize::new(256, 512);
    /// Repetitions of each case that needs F running, each on a fresh
    /// renderer.
    const REPS: usize = 4;

    fn fresh() -> MetalRenderer {
        let r = MetalRenderer::new().expect("a Metal device");
        assert_eq!(r.queued_fills(), 0, "a fresh renderer queues nothing");
        r
    }

    // ---------------------------------------------------------- helpers

    /// X: a large rectangle, many pieces per instance.
    fn x_fill() -> PreparedFill {
        fill(rect(0, 0, 160, 160), FillRule::NonZero)
    }

    /// 400 rectangles on a [`SIZE`] surface; `shape` 0, 1 or 2 makes each
    /// batch's rectangles a little different (as `gpu_batch.rs`).
    fn rectangles(shape: i32) -> Vec<PreparedFill> {
        (0..400)
            .map(|k| {
                let (x, y) = (k % 20 * 12 + shape, k / 20 * 24);
                fill(
                    rect(x, y, x + 3 + (k + shape) % 7, y + 4 + (k + shape) % 9),
                    FillRule::NonZero,
                )
            })
            .collect()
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

    /// F: [`BIG`], X in 576 places and each of `ids` once, all damaged.
    fn long_frame(x: RasterId, ids: &[RasterId]) -> Frame {
        let mut f = Frame::new(BIG, BACKGROUND);
        for layer in 0..4 {
            for k in 0..144 {
                let (dx, dy) = (k % 12 * 170 + layer * 7, k / 12 * 170 + layer * 5);
                f.instances.push(instance(x, dx, dy, ADDED, 0));
            }
        }
        f.instances.extend(
            ids.iter()
                .map(|&id| instance(id, 0, 0, Color::new(0, 180, 0, 255), 0)),
        );
        f.damage = vec![Rect::of_surface(BIG)];
        f
    }

    /// A frame of [`SIZE`] with one instance of each of `ids`, colours
    /// cycling, the whole surface damaged.
    fn frame_of(ids: &[RasterId]) -> Frame {
        const COLORS: [Color; 3] = [
            Color::new(200, 0, 0, 200),
            Color::new(0, 180, 0, 255),
            Color::new(0, 0, 255, 255),
        ];
        let mut f = Frame::new(SIZE, BACKGROUND);
        f.instances = ids
            .iter()
            .enumerate()
            .map(|(k, &id)| instance(id, 0, 0, COLORS[k % 3], 0))
            .collect();
        f.damage = vec![Rect::of_surface(SIZE)];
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

    /// The `Tally` waits `f` counts.
    fn waits_of(f: impl FnOnce()) -> u64 {
        let start = tally();
        f();
        tally().since(start).waits
    }

    /// A fill's segments and rule as the model takes them.
    struct Queued {
        segments: Vec<LayoutSegment>,
        rule: u32,
    }

    /// The model's pool after `batches`, in order, each fill with the
    /// header slot given beside it.
    fn model_pool(batches: &[(&[PreparedFill], &[u32])]) -> PoolBuffers {
        let mut pool = PoolBuffers::default();
        for (fills, slots) in batches {
            assert_eq!(fills.len(), slots.len());
            let q: Vec<Queued> = fills
                .iter()
                .map(|f| Queued {
                    segments: rasterize::segments_of(f),
                    rule: rasterize::rule_word(f.rule),
                })
                .collect();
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

    /// X and batch A queued on `r` and `cpu`, then F naming them rendered
    /// in place on `r` and not waited for: F's token, X's ids and A's.
    #[allow(clippy::type_complexity)]
    fn start_long_frame(
        what: &str,
        r: &mut MetalRenderer,
        cpu: &mut CpuRenderer,
        a: &[PreparedFill],
    ) -> (InPlace, [RasterId; 2], Vec<RasterId>, Vec<RasterId>) {
        let x = r.rasterize(&x_fill()).expect("rasterize X");
        let cpu_x = cpu.rasterize(&x_fill()).expect("cpu rasterize X");
        let ids = r.rasterize_all(a).expect("rasterize_all of A");
        let cpu_ids = one_at_a_time(cpu, a);
        let f = long_frame(x, &ids);
        let token = r
            .render_in_place(&f, T16, &f.damage.clone())
            .unwrap_or_else(|e| panic!("{what}: F: {e}"));
        assert_eq!(r.queued_fills(), 0, "{what}: F took the queue");
        (token, [x, cpu_x], ids, cpu_ids)
    }

    // ---------------------------------------------------------- no wait

    /// The testing plan's "queued fills after an unwaited flushing frame
    /// make no wait": F carries X and batch A and is not waited for;
    /// batch B queued; G, a frame naming B, rendered in place (its flush
    /// joined). G's frame log shows no blocking wait; F's running just
    /// before G is recorded and must be seen at least once. Then every
    /// raster's value and G's pixels are `cpu`'s.
    ///
    /// READING: "no wait" is checked as `FrameLog::waits` (blocking waits)
    /// being 0, not `waits_made`: G reclaims frame slot 0 when F has
    /// completed by its poll, which counts one wait that does not block
    /// (`reclaim`), and frame slot 1, holding no value, when F runs.
    fn no_wait() {
        let mut running = 0;
        for rep in 0..REPS {
            let what = format!("B queued after F, repetition {rep}");
            let mut r = fresh();
            let mut cpu = CpuRenderer::new();
            let a = rectangles(0);
            let b = rectangles(1);
            let (token_f, [x, cpu_x], a_ids, cpu_a) = start_long_frame(&what, &mut r, &mut cpu, &a);
            let b_ids = r.rasterize_all(&b).expect("rasterize_all of B");
            let cpu_b = one_at_a_time(&mut cpu, &b);
            let in_flight = !token_f.is_complete();
            running += usize::from(in_flight);
            let g = frame_of(&b_ids);
            let token_g = r
                .render_in_place(&g, T16, &g.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: G: {e}"));
            let log = r.frame_log();
            println!("{what}: F running before G {in_flight}; G's log {log:?}");
            assert_eq!(r.queued_fills(), 0, "{what}: G took the queue");
            assert_eq!(
                log.waits, 0,
                "{what}: G's blocking waits, F running before G: {in_flight}"
            );
            token_g.wait();
            token_f.wait();
            assert_pixels(&what, &token_g, &cpu_target(&mut cpu, &frame_of(&cpu_b)));
            assert_values_cpu(&what, &mut r, &[x], &mut cpu, &[cpu_x], 0..1);
            assert_values_cpu(&what, &mut r, &a_ids, &mut cpu, &cpu_a, 0..a.len());
            assert_values_cpu(&what, &mut r, &b_ids, &mut cpu, &cpu_b, 0..b.len());
        }
        println!("no wait: F running before G in {running} of {REPS} repetitions");
        assert!(
            running > 0,
            "F was complete before G in every repetition ({REPS}): the case shows nothing"
        );
    }

    // ---------------------------------------------------- three batches

    /// The testing plan's "GPU, staging (tl5)": `gpu_batch`'s
    /// `after_frame_second_batch` with one batch more and no waits. F
    /// carries X and batch A (value f, set 0); batch B is flushed by
    /// `flush_no_wait` (value v2 > f), which makes no `Tally` wait
    /// whichever set it takes; batch C is carried by G, rendered in place.
    ///
    /// How both sets are known busy at G's flush: set 0 is busy until f
    /// and set 1 (if B took it) until v2 > f, so both are busy exactly
    /// when f is not complete (if f completed before B's flush, B took
    /// set 0 and set 1 is free). `completed()` is read just before G:
    /// when it is at least f, G's log must show no blocking wait; when it
    /// is below, at most one (f may complete between the read and G's own
    /// poll). Over the repetitions both sets must have been seen busy at
    /// least once and G's log must have shown exactly one blocking wait at
    /// least once.
    ///
    /// READING: "the log shows a wait only where both sets were busy" is
    /// read as G's `FrameLog`, since a flush apart (`flush_no_wait`) has
    /// no frame log; B's flush is checked by its `Tally` waits instead.
    /// READING: "a wait" and "exactly one" are read as blocking waits
    /// (`FrameLog::waits`): at most one per repetition, one seen at least
    /// once, since whether f is still running at G's own poll cannot be
    /// read from outside. `waits_made` is not checked: G reclaims frame
    /// slot 0 (busy until f) whenever f has completed by its poll, after
    /// the set's wait or without one, which counts one wait that does not
    /// block.
    fn three_batches() {
        let (mut both_busy, mut one_blocking) = (0, 0);
        for rep in 0..REPS {
            let what = format!("three batches, repetition {rep}");
            let mut r = fresh();
            let mut cpu = CpuRenderer::new();
            let a = rectangles(0);
            let b = rectangles(1);
            let c = rectangles(2);
            let (token_f, [x, cpu_x], a_ids, cpu_a) = start_long_frame(&what, &mut r, &mut cpu, &a);
            let f = token_f.value();
            let b_ids = r.rasterize_all(&b).expect("rasterize_all of B");
            let cpu_b = one_at_a_time(&mut cpu, &b);
            let b_waits = waits_of(|| r.flush_no_wait());
            let v2 = r
                .ready_at(b_ids[0])
                .expect("B held")
                .expect("B flushed by flush_no_wait");
            println!("{what}: F {f:?}, B's flush {v2:?}, Tally waits of B's flush {b_waits}");
            assert_eq!(
                b_waits, 0,
                "{what}: B's flush, with at most set 0 busy, made Tally waits"
            );
            assert!(v2 > f, "{what}: B's flush {v2:?} after F {f:?}");
            let c_ids = r.rasterize_all(&c).expect("rasterize_all of C");
            let cpu_c = one_at_a_time(&mut cpu, &c);
            let before = r.completed();
            let busy = before < f;
            both_busy += usize::from(busy);
            let g = frame_of(&c_ids);
            let token_g = r
                .render_in_place(&g, T16, &g.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: G: {e}"));
            let log = r.frame_log();
            println!(
                "{what}: completed before G {before:?}, both sets busy {busy}; G's log {log:?}"
            );
            if busy {
                assert!(
                    log.waits <= 1,
                    "{what}: both sets busy: G made {} blocking waits (at most one)",
                    log.waits
                );
                one_blocking += usize::from(log.waits == 1);
            } else {
                assert_eq!(
                    log.waits, 0,
                    "{what}: a set was free at G (completed {before:?} ≥ F {f:?}): G blocked"
                );
            }
            token_g.wait();
            token_f.wait();
            assert_pixels(&what, &token_g, &cpu_target(&mut cpu, &frame_of(&cpu_c)));
            assert_values_cpu(&what, &mut r, &[x], &mut cpu, &[cpu_x], 0..1);
            assert_values_cpu(&what, &mut r, &a_ids, &mut cpu, &cpu_a, 0..a.len());
            assert_values_cpu(&what, &mut r, &b_ids, &mut cpu, &cpu_b, 0..b.len());
            assert_values_cpu(&what, &mut r, &c_ids, &mut cpu, &cpu_c, 0..c.len());
        }
        println!(
            "three batches: both sets busy before G in {both_busy} of {REPS} repetitions, G \
             blocked once in {one_blocking}"
        );
        assert!(
            both_busy > 0,
            "F was complete before G in every repetition ({REPS}): both sets were never busy"
        );
        assert!(
            one_blocking > 0,
            "G's log never showed the one blocking wait for the older set ({both_busy} \
             repetitions with both busy)"
        );
    }

    // ------------------------------------------------- first free by index

    /// Three flushes of the same 400 rectangles into a pool forced large
    /// enough for all three, each by `flush_no_wait` and then waited for
    /// with `wait_until` of its value: the first creates the buffers, the
    /// second and third none (set 0, free again, is taken; alternating
    /// would create set 1's on the second). The pool is the model's of
    /// the three batches at slots 0 to 1199.
    fn first_free() {
        let what = "three flushes, each waited for before the next";
        let batch = rectangles(0);
        let n = batch.len() as u32;
        let slots: Vec<Vec<u32>> = (0..3).map(|k| (k * n..(k + 1) * n).collect()).collect();
        let want = model_pool(&[
            (&batch, &slots[0]),
            (&batch, &slots[1]),
            (&batch, &slots[2]),
        ]);
        let mut r = fresh();
        r.force_pool_capacity(
            (2 * want.state.entry_end).max(1),
            (2 * want.state.row_end).max(1),
        );
        let mut created = Vec::new();
        for k in 0..3 {
            let ids = r.rasterize_all(&batch).expect("rasterize_all");
            r.flush_no_wait();
            created.push(r.flush_log().buffers_created);
            let v = r.ready_at(ids[0]).expect("held").expect("flushed");
            r.wait_until(v);
            assert!(r.completed() >= v, "{what}: flush {k}: waited for");
        }
        println!("{what}: buffers created by flush {created:?}");
        assert!(created[0] > 0, "{what}: the first flush created no buffer");
        assert_eq!(
            created[1..],
            [0, 0],
            "{what}: buffers created by the second and third flushes (set 0 is free)"
        );
        assert_eq!(r.pool_log().grows, 0, "{what}: pool growth");
        assert_buffers_equal(what, &pool_buffers(&r.pool()), &pool_buffers(&want));
    }

    // ----------------------------------------------- never in flight

    /// Frames rendered with `render` (each waited for before it returns),
    /// each carrying a new batch of 400 rectangles of one shape, the pool
    /// forced large enough for all: no flush is made while another is in
    /// flight, so set 1 is never used and every frame after the first
    /// creates no buffer. Every frame's pixels are `cpu`'s.
    fn never_in_flight() {
        const FRAMES: usize = 4;
        let what = "frames waited for, each carrying a batch";
        let batch = rectangles(0);
        let n = batch.len() as u32;
        let slots: Vec<Vec<u32>> = (0..FRAMES as u32)
            .map(|k| (k * n..(k + 1) * n).collect())
            .collect();
        let batches: Vec<(&[PreparedFill], &[u32])> = slots
            .iter()
            .map(|s| (batch.as_slice(), s.as_slice()))
            .collect();
        let want = model_pool(&batches);
        let mut r = fresh();
        r.force_pool_capacity(
            (2 * want.state.entry_end).max(1),
            (2 * want.state.row_end).max(1),
        );
        let mut cpu = CpuRenderer::new();
        let mut created = Vec::new();
        for k in 0..FRAMES {
            let ids = r.rasterize_all(&batch).expect("rasterize_all");
            let cpu_ids = one_at_a_time(&mut cpu, &batch);
            let mut got = Target::new(SIZE);
            r.render(&frame_of(&ids), T16, &mut got)
                .unwrap_or_else(|e| panic!("{what}: frame {k}: {e}"));
            created.push(r.frame_log().buffers_created);
            let cmp = compare_exact(&got, &cpu_target(&mut cpu, &frame_of(&cpu_ids)));
            assert!(cmp.equal(), "{what}: frame {k}: differs from cpu: {cmp}");
        }
        println!("{what}: buffers created by frame {created:?}");
        assert!(created[0] > 0, "{what}: the first frame created no buffer");
        assert!(
            created[1..].iter().all(|&c| c == 0),
            "{what}: buffers created by frame {created:?} (set 1 grown though never used)"
        );
        assert_buffers_equal(what, &pool_buffers(&r.pool()), &pool_buffers(&want));
    }

    // ------------------------------------------ release and staging

    /// F carries X and batch A (slots 0 to 400) and is not waited for;
    /// batch B queued (slots 401 to 800) while F runs, so that its flush
    /// takes set 1; B's fill 7 (slot 408) released before that flush: no
    /// `Tally` wait, `queued_fills()` 399, the id unknown. G, naming the
    /// rest of B, rendered in place. Then every other raster's value and
    /// G's pixels are `cpu`'s, and the pool is the model's of X and A and
    /// of B without fill 7 (whose header is unspecified in both): fill
    /// 7's segments never reached the GPU. F's running just before G is
    /// recorded and must be seen at least once.
    ///
    /// READING: "a fill queued into the second set" is read as a fill
    /// queued while set 0's flush (F's) runs, so that the flush that
    /// takes it writes set 1: fills are written into a staging set only
    /// when a flush plans them (`flush_queue`), not when queued.
    fn release() {
        let mut running = 0;
        for rep in 0..REPS {
            let what = format!("B's fill 7 released before B's flush, repetition {rep}");
            let mut r = fresh();
            let mut cpu = CpuRenderer::new();
            let a = rectangles(0);
            let b = rectangles(1);
            let (token_f, [x, cpu_x], a_ids, cpu_a) = start_long_frame(&what, &mut r, &mut cpu, &a);
            let b_ids = r.rasterize_all(&b).expect("rasterize_all of B");
            let cpu_b = one_at_a_time(&mut cpu, &b);
            let k = 7;
            let waits = waits_of(|| r.release(b_ids[k]).expect("release"));
            cpu.release(cpu_b[k]).expect("cpu release");
            assert_eq!(waits, 0, "{what}: the release made Tally waits");
            assert_eq!(
                r.queued_fills() as usize,
                b.len() - 1,
                "{what}: B less the fill released"
            );
            let live: Vec<usize> = (0..b.len()).filter(|&n| n != k).collect();
            let rest: Vec<RasterId> = live.iter().map(|&n| b_ids[n]).collect();
            let cpu_rest: Vec<RasterId> = live.iter().map(|&n| cpu_b[n]).collect();
            let in_flight = r.completed() < token_f.value();
            running += usize::from(in_flight);
            let g = frame_of(&rest);
            let token_g = r
                .render_in_place(&g, T16, &g.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: G: {e}"));
            println!(
                "{what}: F running before G {in_flight}; G's log {:?}",
                r.frame_log()
            );
            assert_eq!(r.queued_fills(), 0, "{what}: G took the queue");
            token_g.wait();
            token_f.wait();
            assert_pixels(&what, &token_g, &cpu_target(&mut cpu, &frame_of(&cpu_rest)));
            assert_values_cpu(&what, &mut r, &[x], &mut cpu, &[cpu_x], 0..1);
            assert_values_cpu(&what, &mut r, &a_ids, &mut cpu, &cpu_a, 0..a.len());
            assert_values_cpu(&what, &mut r, &b_ids, &mut cpu, &cpu_b, live.clone());
            assert_eq!(
                r.raster_value(b_ids[k]).err(),
                Some(Error::UnknownRaster {
                    raster: b_ids[k],
                    instance: None
                }),
                "{what}: fill 7 released"
            );
            let n = a.len() as u32 + 1;
            let mut xa = vec![x_fill()];
            xa.extend(a.iter().cloned());
            let xa_slots: Vec<u32> = (0..n).collect();
            let b_rest: Vec<PreparedFill> = live.iter().map(|&m| b[m].clone()).collect();
            let released = n + k as u32;
            let b_slots: Vec<u32> = (n..n + b.len() as u32).filter(|&s| s != released).collect();
            let mut want = model_pool(&[(&xa, &xa_slots), (&b_rest, &b_slots)]);
            let mut got = r.pool();
            // A released slot's header is unspecified.
            for p in [&mut got, &mut want] {
                if let Some(h) = p.headers.get_mut(released as usize) {
                    *h = Default::default();
                }
            }
            assert_buffers_equal(&what, &pool_buffers(&got), &pool_buffers(&want));
        }
        println!("release: F running before G in {running} of {REPS} repetitions");
        assert!(
            running > 0,
            "F was complete before G in every repetition ({REPS}): set 1 was never taken"
        );
    }
}
