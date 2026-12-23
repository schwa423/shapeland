// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The timeline's public queries (design/014, "The public surface" and
//! "Testing plan", item Queries (tl3)): `MetalRenderer::completed`,
//! `ready_at`, `wait_until` and `InPlace::value`, as cases of the GPU
//! harness (`harness`, described in `gpu.rs`): in a child process under
//! API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - `ready_at` is `None` while a fill is queued, then a value at most
//!   issued once a flush wrote it: by `flush()`, by a render that joined
//!   the flush (the render's value), and by a chunked fill's flush
//!   (reached through the `force_piece_capacity` hook and
//!   `flush_no_wait`). It is `UnknownRaster` for an id never given and
//!   for a released one.
//! - After `wait_until` of a raster's ready-at, `completed()` is at least
//!   it, and nothing is in flight when `raster_value` of it is called (so
//!   none of its waits can block); its value is `cpu`'s. A call of
//!   `wait_until` counts one wait in the thread's `Tally`, whether or not
//!   it blocked.
//! - `completed()` never decreases over frames, never exceeds the newest
//!   `InPlace::value()`, is 0 (issued) on a fresh renderer, advances by
//!   polling alone, and does not block: right after an unwaited render
//!   in place of the Line scene it is below the token's value at least
//!   once over the repetitions.
//! - `InPlace::value()` increases strictly over frames that render; a
//!   frame with an empty damage argument renders nothing and its value
//!   is issued at its return (the previous render's, or its own flush's
//!   when it carries one); `wait_until(token.value())` leaves the token
//!   complete.
//! - `wait_until` above issued panics.
//! - Calling every query between every step of the Glyph scene's frames
//!   leaves `cpu`'s pixels byte for byte.
//!
//! "Issued" is read as the value of a render in place with an empty
//! damage argument and nothing queued, which commits nothing (its frame
//! log shows no command buffer): the surface has no query of its own for
//! it.
//!
//! Two cases probe a difference between the design and the surface and
//! are ignored (see each one): after `wait_until(ready_at)`,
//! `raster_value` still waits for a later flush in flight, with or
//! without a compaction of the pool in it.
//!
//! A case of a fault found later: a second compaction due while the
//! first runs waits for the compaction's table.
//!
//! Mutations checked (each applied to `spinext-metal/src/` alone, then
//! restored):
//! - `GpuPool::ready_at` returning `Some` for a queued fill fails
//!   `ready_at_through_flush` (`Some(0)` while queued).
//! - `MetalRenderer::completed` returning issued fails
//!   `completed_does_not_block` (no frame seen in flight).
//! - `MetalRenderer::wait_until` returning without waiting fails
//!   `ready_at_through_flush` (no `Tally` wait counted).
//! - `InPlace::value` returning the previous frame's value (issued before
//!   the render) fails `in_place_value` (not increasing).
//! - `MetalRenderer::completed` returning completed as last seen, without
//!   polling, fails `completed_advances_by_polling`.
//! - `MetalRenderer::wait_until` without its own check above issued (the
//!   timeline's internal assert panics instead) fails
//!   `wait_until_above_issued_panics` (the message).

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, Ran, Validation, run_case, run_in_child};

/// A few small fills, or the Glyph scene, on a few renderers.
const SMALL: Duration = Duration::from_secs(5 * 60);
/// The Line scene, rendered several times under shader validation.
const LINE: Duration = Duration::from_secs(10 * 60);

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

/// `ready_at` through `flush()`: `None` while queued, then the flush's
/// value, at most issued; `wait_until` of it counts one `Tally` wait and
/// leaves nothing in flight; `raster_value` is `cpu`'s; a released id
/// and an id never given are unknown; a fresh renderer's completed and
/// issued are 0.
#[test]
fn ready_at_through_flush() {
    run_in_child("timeline/ready_at_flush", SMALL);
}

/// `ready_at` of fills flushed by the render that carried them: the
/// render's value; after `wait_until` of it, completed is at least it,
/// nothing is in flight, and the values are `cpu`'s.
#[test]
fn ready_at_through_a_render() {
    run_in_child("timeline/ready_at_render", LINE);
}

/// `ready_at` of a chunked fill and of the fills flushed beside it, by
/// a flush not waited for: a value at most issued once flushed, and
/// `cpu`'s values after `wait_until`.
#[test]
fn ready_at_of_a_chunked_fill() {
    run_in_child("timeline/ready_at_chunked", SMALL);
}

/// `completed()` over a sequence of frames, some waited for: never
/// decreasing, never above the newest token's value.
#[test]
fn completed_is_monotone_and_bounded() {
    run_in_child("timeline/completed_monotone", SMALL);
}

/// `completed()` reaches an unwaited render's value by polling alone.
#[test]
fn completed_advances_by_polling() {
    run_in_child("timeline/completed_polls", SMALL);
}

/// `completed()` right after an unwaited render in place of the Line
/// scene is below the token's value at least once.
#[test]
fn completed_does_not_block() {
    run_in_child("timeline/completed_in_flight", LINE);
}

/// `InPlace::value()`: increasing over rendering frames; issued for a
/// frame that renders nothing; complete after `wait_until` of it.
#[test]
fn in_place_value() {
    run_in_child("timeline/in_place_value", SMALL);
}

/// `wait_until` above issued panics. Without `SPINEXT_REQUIRE_METAL=1`
/// the case is skipped, and the parent panics with the expected text
/// itself, as every skipped case passes.
#[test]
#[should_panic(expected = "is above the last value issued")]
fn wait_until_above_issued_panics() {
    let case = "timeline/wait_above_issued";
    match run_case(case, SMALL, Validation::Full) {
        Err(failure) => panic!("{failure}"),
        Ok(Ran::Passed) => {}
        Ok(Ran::Skipped) => {
            panic!("GPU case {case} skipped; it checks that it is above the last value issued")
        }
    }
}

/// Every query called between every step of the Glyph scene's frames,
/// rendered in place, leaves `cpu`'s pixels.
#[test]
fn queries_leave_the_pixels() {
    run_in_child("timeline/pixels", SMALL);
}

/// After `wait_until(ready_at(R))`, `raster_value(R)` makes no blocking
/// wait, though a later flush (no compaction) is in flight.
#[test]
fn raster_value_after_a_later_flush() {
    run_in_child("timeline/later_flush", SMALL);
}

/// After `wait_until(ready_at(R))`, `raster_value(R)` makes no blocking
/// wait, though a later flush that compacts the pool is in flight.
#[test]
fn raster_value_after_a_compaction() {
    run_in_child("timeline/compaction", SMALL);
}

/// A second compaction due while the frame that carries the first still
/// runs waits for it before the CPU writes the compaction's table again
/// (design/014, I2), though every raster is learned and no release is
/// pending. The kept rasters' values are `cpu`'s.
#[test]
fn a_second_compaction_waits_for_the_table() {
    run_in_child("timeline/two_compactions", SMALL);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    use objc2::rc::autoreleasepool;
    use spinext_core::layout::Segment as LayoutSegment;
    use spinext_core::{
        Color, Error, FillRule, Frame, PreparedFill, RasterId, Rect, Renderer, Segment,
        SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, tally};
    use spinext_metal::model::batch::{FillSegments, batch_tables};
    use spinext_metal::model::rasterize;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_metal::renderer::{InPlace, MetalRenderer, TimelineValue};
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::scene::FillId;

    use super::common::{Case, multiapp_cases, sequence_fills};
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{fill, instance, overlap, triangle};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "timeline/ready_at_flush" => ready_at_flush(),
            "timeline/ready_at_render" => ready_at_render(),
            "timeline/ready_at_chunked" => ready_at_chunked(),
            "timeline/completed_monotone" => completed_monotone(),
            "timeline/completed_polls" => completed_polls(),
            "timeline/completed_in_flight" => completed_in_flight(),
            "timeline/in_place_value" => in_place_value(),
            "timeline/wait_above_issued" => wait_above_issued(),
            "timeline/pixels" => pixels(),
            "timeline/later_flush" => raster_value_probe(false),
            "timeline/compaction" => raster_value_probe(true),
            "timeline/two_compactions" => two_compactions(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    const T16: TileSize = TileSize::T16;
    const BACKGROUND: Color = Color::new(10, 10, 10, 255);

    fn fresh() -> MetalRenderer {
        MetalRenderer::new().expect("a Metal device")
    }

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

    /// The renderer's issued value: that of a render in place with an
    /// empty damage argument and nothing queued, which commits nothing.
    /// At `size`, the size of the renderer's renders, so that the target
    /// buffer is kept.
    #[track_caller]
    fn issued(r: &mut MetalRenderer, size: SurfaceSize) -> TimelineValue {
        assert_eq!(r.queued_fills(), 0, "issued is read with nothing queued");
        let token = r
            .render_in_place(&Frame::new(size, BACKGROUND), T16, &[])
            .expect("an empty render in place");
        let log = r.frame_log();
        assert_eq!(
            log.command_buffers, 0,
            "reading issued committed a command buffer: {log:?}"
        );
        token.value()
    }

    /// `wait_until(value)` on `r`, returning the `Tally` waits it counted.
    fn wait_counted(r: &MetalRenderer, value: TimelineValue) -> u64 {
        let start = tally();
        r.wait_until(value);
        tally().since(start).waits
    }

    /// `r.ready_at(id)` is `UnknownRaster` naming `id`.
    #[track_caller]
    fn assert_unknown(what: &str, r: &MetalRenderer, id: RasterId) {
        match r.ready_at(id) {
            Err(Error::UnknownRaster { raster, instance }) => {
                assert_eq!(
                    (raster, instance),
                    (id, None),
                    "{what}: the error names the id"
                );
            }
            other => panic!("{what}: ready_at({id:?}) is {other:?}, not UnknownRaster"),
        }
    }

    /// `r.ready_at(id)`, the id known.
    #[track_caller]
    fn ready(what: &str, r: &MetalRenderer, id: RasterId) -> Option<TimelineValue> {
        r.ready_at(id)
            .unwrap_or_else(|e| panic!("{what}: ready_at({id:?}): {e}"))
    }

    /// `r`'s value of `id` equals `cpu`'s of `cpu_id`.
    #[track_caller]
    fn assert_value_cpu(
        what: &str,
        r: &mut MetalRenderer,
        id: RasterId,
        cpu: &mut CpuRenderer,
        cpu_id: RasterId,
    ) {
        let got = r
            .raster_value(id)
            .unwrap_or_else(|e| panic!("{what}: raster_value({id:?}): {e}"));
        let want = cpu.raster_value(cpu_id).expect("cpu raster value");
        assert!(
            got == want,
            "{what}: the value of {id:?} differs from cpu's"
        );
    }

    /// A frame of `size` with one instance of each of `ids` at its own
    /// place, the whole surface damaged.
    fn frame_of(ids: &[RasterId], size: SurfaceSize) -> Frame {
        let mut f = Frame::new(size, BACKGROUND);
        f.instances = ids
            .iter()
            .map(|&id| instance(id, 0, 0, Color::new(0, 120, 200, 255), 0))
            .collect();
        f
    }

    /// R20's largest coordinate.
    const M: i32 = 1 << 20;

    /// A triangle over the whole of R20's range: over any small piece
    /// capacity, so chunked.
    fn huge() -> PreparedFill {
        fill(
            vec![
                Segment::new(-M, -M, M, M),
                Segment::new(M, M, -M, M),
                Segment::new(-M, M, -M, -M),
            ],
            FillRule::NonZero,
        )
    }

    /// The piece bound of `f` alone, as a flush computes it.
    fn piece_bound(f: &PreparedFill) -> u64 {
        let segments: Vec<LayoutSegment> = rasterize::segments_of(f);
        batch_tables(&[FillSegments {
            segments: &segments,
            rule: rasterize::rule_word(f.rule),
            header: 0,
        }])
        .pieces_bound
    }

    // ------------------------------------------------------- ready_at

    fn ready_at_flush() {
        let what = "two small fills flushed by flush()";
        let size = SurfaceSize::new(64, 64);
        let mut r = fresh();
        assert_eq!(
            r.completed(),
            TimelineValue::ZERO,
            "{what}: fresh completed"
        );
        assert_unknown(what, &r, RasterId(0));
        assert_eq!(
            issued(&mut r, size),
            TimelineValue::ZERO,
            "{what}: fresh issued"
        );
        assert_eq!(
            r.completed(),
            TimelineValue::ZERO,
            "{what}: fresh completed"
        );
        assert_eq!(
            wait_counted(&r, TimelineValue::ZERO),
            1,
            "{what}: wait_until(0) on a fresh renderer counts one wait"
        );

        let fills = [triangle(), overlap()];
        let ids = r.rasterize_all(&fills).expect("the fills rasterize");
        let mut cpu = CpuRenderer::new();
        let cpu_ids = cpu.rasterize_all(&fills).expect("cpu rasterize");
        for &id in &ids {
            assert_eq!(ready(what, &r, id), None, "{what}: queued {id:?}");
        }
        assert_eq!(r.queued_fills(), 2, "{what}: queued");
        r.flush();
        let v = ready(what, &r, ids[0]).expect("flushed: a ready-at");
        assert_eq!(
            ready(what, &r, ids[1]),
            Some(v),
            "{what}: one flush, one value"
        );
        let issued_now = issued(&mut r, size);
        println!("{what}: ready-at {v:?}, issued {issued_now:?}");
        assert!(
            TimelineValue::ZERO < v && v <= issued_now,
            "{what}: ready-at {v:?}, issued {issued_now:?}"
        );
        assert!(r.completed() >= v, "{what}: flush() waited for its flush");
        assert_eq!(
            wait_counted(&r, v),
            1,
            "{what}: wait_until of a complete value counts one wait"
        );
        let completed = r.completed();
        assert!(
            completed >= v,
            "{what}: completed {completed:?} below {v:?}"
        );
        assert_eq!(
            completed, issued_now,
            "{what}: something in flight at raster_value"
        );
        for k in 0..2 {
            assert_value_cpu(what, &mut r, ids[k], &mut cpu, cpu_ids[k]);
        }

        r.release(ids[0]).expect("release");
        assert_unknown(what, &r, ids[0]);
        assert_eq!(ready(what, &r, ids[1]), Some(v), "{what}: the other kept");
        assert_unknown(what, &r, RasterId(1000));
    }

    fn ready_at_render() {
        let case = scene("Line");
        let fills = prepared(&case.sequence);
        let size = case.sequence.initial.frame.size;
        let what = format!(
            "{} at T16, its fills carried by the first render",
            case.name
        );
        let mut r = fresh();
        let mut cpu = CpuRenderer::new();
        let ids = rasterize_all(&mut r, &fills);
        let cpu_ids = rasterize_all(&mut cpu, &fills);
        for id in ids.values() {
            assert_eq!(ready(&what, &r, *id), None, "{what}: queued {id:?}");
        }
        let mut frame = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        frame.damage = vec![Rect::of_surface(size)];
        let token = r
            .render_in_place(&frame, T16, &frame.damage.clone())
            .expect("in place");
        let v = token.value();
        let flush = r.flush_log();
        assert_eq!(flush.fills as usize, fills.len(), "{what}: {flush:?}");
        assert_eq!(flush.command_buffers, 0, "{what}: joined: {flush:?}");
        for id in ids.values() {
            assert_eq!(
                ready(&what, &r, *id),
                Some(v),
                "{what}: {id:?}'s ready-at is the render's value"
            );
        }
        let running = r.completed() < v;
        let waits = wait_counted(&r, v);
        let completed = r.completed();
        let issued_now = issued(&mut r, size);
        println!(
            "{what}: value {v:?}, running before wait_until {running}, completed after \
             {completed:?}, issued {issued_now:?}"
        );
        assert_eq!(waits, 1, "{what}: wait_until counts one wait");
        assert!(
            completed >= v,
            "{what}: completed {completed:?} below {v:?}"
        );
        assert!(v <= issued_now, "{what}: {v:?} above issued {issued_now:?}");
        assert_eq!(
            completed, issued_now,
            "{what}: something in flight at raster_value"
        );
        assert!(token.is_complete(), "{what}: the token is complete");
        for (fill, id) in ids.iter().take(4) {
            assert_value_cpu(&what, &mut r, *id, &mut cpu, cpu_ids[fill]);
        }
    }

    fn ready_at_chunked() {
        let big = huge();
        let fills = vec![triangle(), big.clone(), overlap()];
        let capacity = piece_bound(&big) / 3;
        let what = format!("the huge fill at a piece capacity of {capacity}, flush not waited");
        let mut r = fresh();
        r.force_piece_capacity(capacity as u32);
        let ids = r.rasterize_all(&fills).expect("the fills rasterize");
        let mut cpu = CpuRenderer::new();
        let cpu_ids = cpu.rasterize_all(&fills).expect("cpu rasterize");
        for &id in &ids {
            assert_eq!(ready(&what, &r, id), None, "{what}: queued {id:?}");
        }
        r.flush_no_wait();
        let log = r.flush_log();
        assert_eq!(log.chunked_fills, 1, "{what}: chunked: {log:?}");
        let values: Vec<TimelineValue> = ids
            .iter()
            .map(|&id| ready(&what, &r, id).expect("flushed: a ready-at"))
            .collect();
        let issued_now = issued(&mut r, SurfaceSize::new(64, 64));
        println!("{what}: ready-at {values:?}, issued {issued_now:?}, {log:?}");
        for &v in &values {
            assert!(
                TimelineValue::ZERO < v && v <= issued_now,
                "{what}: ready-at {v:?}, issued {issued_now:?}"
            );
        }
        // The latest first: after it nothing is in flight.
        let mut order: Vec<usize> = (0..ids.len()).collect();
        order.sort_by_key(|&k| std::cmp::Reverse(values[k]));
        for (n, k) in order.into_iter().enumerate() {
            let v = values[k];
            assert_eq!(wait_counted(&r, v), 1, "{what}: wait_until counts one wait");
            let completed = r.completed();
            assert!(
                completed >= v,
                "{what}: completed {completed:?} below {v:?}"
            );
            if n == 0 {
                assert_eq!(
                    completed, issued_now,
                    "{what}: something in flight at raster_value"
                );
            }
            assert_value_cpu(&what, &mut r, ids[k], &mut cpu, cpu_ids[k]);
        }
    }

    // ------------------------------------------------------ completed

    /// The Glyph scene's first frame, its fills queued on a fresh
    /// renderer, the whole surface damaged.
    fn glyph() -> (MetalRenderer, Frame, BTreeMap<FillId, PreparedFill>) {
        let case = scene("Glyph");
        let fills = prepared(&case.sequence);
        let mut r = fresh();
        let ids = rasterize_all(&mut r, &fills);
        let mut frame = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        frame.damage = vec![Rect::of_surface(frame.size)];
        (r, frame, fills)
    }

    /// One sample of `completed()` in [`completed_monotone`]: not below
    /// `last`, not above `newest`; `last` becomes it.
    #[track_caller]
    fn sample(
        what: &str,
        r: &MetalRenderer,
        last: &mut TimelineValue,
        newest: TimelineValue,
        samples: &mut Vec<u64>,
    ) {
        let c = r.completed();
        assert!(c >= *last, "{what}: completed {c:?} after {last:?}");
        assert!(
            c <= newest,
            "{what}: completed {c:?} above the newest value {newest:?}"
        );
        *last = c;
        samples.push(c.get());
    }

    fn completed_monotone() {
        let what = "Glyph at T16, twelve renders in place, every fourth waited";
        let (mut r, frame, _) = glyph();
        assert_eq!(r.completed(), TimelineValue::ZERO, "{what}: fresh");
        let mut last = TimelineValue::ZERO;
        let mut newest = TimelineValue::ZERO;
        let mut samples = Vec::new();
        let mut tokens: Vec<InPlace> = Vec::new();
        for n in 0..12 {
            let token = r
                .render_in_place(&frame, T16, &frame.damage.clone())
                .expect("in place");
            newest = token.value();
            let step = format!("{what}, render {n}");
            sample(&step, &r, &mut last, newest, &mut samples);
            sample(&step, &r, &mut last, newest, &mut samples);
            if n % 4 == 3 {
                token.wait();
                sample(&step, &r, &mut last, newest, &mut samples);
                assert_eq!(last, newest, "{step}: waited, nothing after it");
            }
            tokens.push(token);
        }
        r.wait_until(newest);
        sample(what, &r, &mut last, newest, &mut samples);
        assert_eq!(last, newest, "{what}: all waited for");
        println!("{what}: completed {samples:?}, newest {newest:?}");
    }

    fn completed_polls() {
        let what = "Glyph at T16, an unwaited render in place";
        let (mut r, frame, _) = glyph();
        r.render_in_place(&frame, T16, &frame.damage.clone())
            .expect("in place")
            .wait();
        let token = r
            .render_in_place(&frame, T16, &frame.damage.clone())
            .expect("in place");
        let v = token.value();
        let start = Instant::now();
        let mut polls = 0u64;
        while r.completed() < v {
            polls += 1;
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "{what}: completed() did not reach {v:?} in 30 s of polling ({polls} polls)"
            );
            std::thread::sleep(Duration::from_micros(200));
        }
        println!(
            "{what}: completed reached {v:?} after {polls} polls, {:?}",
            start.elapsed()
        );
    }

    /// Renders in place of the Line scene in [`completed_in_flight`].
    const IN_FLIGHT_REPS: usize = 8;

    fn completed_in_flight() {
        let case = scene("Line");
        let fills = prepared(&case.sequence);
        let size = case.sequence.initial.frame.size;
        let what = format!("{} at T16, whole surface", case.name);
        let mut r = fresh();
        let ids = rasterize_all(&mut r, &fills);
        let mut frame = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        frame.damage = vec![Rect::of_surface(size)];
        r.render_in_place(&frame, T16, &frame.damage.clone())
            .expect("in place")
            .wait();
        let mut seen = 0;
        for n in 0..IN_FLIGHT_REPS {
            let token = r
                .render_in_place(&frame, T16, &frame.damage.clone())
                .expect("in place");
            let c = r.completed();
            let v = token.value();
            assert!(c <= v, "{what}, render {n}: completed {c:?} above {v:?}");
            if c < v {
                seen += 1;
            }
            token.wait();
            assert!(r.completed() >= v, "{what}, render {n}: waited");
        }
        println!("{what}: in flight at completed() in {seen} of {IN_FLIGHT_REPS} renders");
        assert!(
            seen > 0,
            "{what}: could not observe a frame in flight: completed() was the token's value \
             right after each of {IN_FLIGHT_REPS} renders in place"
        );
    }

    // ------------------------------------------------- InPlace::value

    fn in_place_value() {
        let what = "Glyph at T16";
        let (mut r, frame, _) = glyph();
        let whole = frame.damage.clone();
        let mut last = TimelineValue::ZERO;
        let mut values = Vec::new();
        let mut tokens = Vec::new();
        for n in 0..5 {
            let token = r.render_in_place(&frame, T16, &whole).expect("in place");
            let v = token.value();
            assert!(v > last, "{what}: render {n}'s value {v:?} after {last:?}");
            values.push(v.get());
            last = v;
            tokens.push(token);
        }
        // Nothing rendered, nothing queued: issued, the last render's.
        let empty = r.render_in_place(&frame, T16, &[]).expect("in place");
        assert_eq!(r.frame_log().command_buffers, 0, "{what}: empty damage");
        assert_eq!(empty.value(), last, "{what}: empty damage, nothing queued");
        r.wait_until(empty.value());
        assert!(empty.is_complete(), "{what}: empty damage token complete");
        for (n, t) in tokens.iter().enumerate() {
            assert!(
                t.is_complete(),
                "{what}: render {n} complete after wait_until"
            );
        }

        // Nothing rendered, a fill queued: its flush alone is committed,
        // and issued at the return is that flush's value.
        let id = r.rasterize(&triangle()).expect("rasterize");
        let flushed = r.render_in_place(&frame, T16, &[]).expect("in place");
        assert_eq!(
            r.frame_log().command_buffers,
            1,
            "{what}: empty damage with a queued fill commits its flush"
        );
        assert_eq!(
            flushed.value(),
            last.next(),
            "{what}: empty damage carrying a flush"
        );
        assert_eq!(
            ready(what, &r, id),
            Some(flushed.value()),
            "{what}: the flushed fill's ready-at"
        );
        r.wait_until(flushed.value());
        assert!(flushed.is_complete(), "{what}: complete after wait_until");
        last = flushed.value();
        values.push(last.get());

        let token = r.render_in_place(&frame, T16, &whole).expect("in place");
        assert!(token.value() > last, "{what}: a render after it");
        values.push(token.value().get());
        r.wait_until(token.value());
        assert!(token.is_complete(), "{what}: complete after wait_until");
        println!("{what}: values {values:?}");
    }

    fn wait_above_issued() {
        let mut r = fresh();
        r.rasterize(&triangle()).expect("rasterize");
        r.flush();
        let issued_now = issued(&mut r, SurfaceSize::new(64, 64));
        r.wait_until(issued_now);
        println!("wait_until({}) of issued returned", issued_now.get());
        r.wait_until(issued_now.next());
    }

    // ---------------------------------------------------------- pixels

    fn pixels() {
        let case = scene("Glyph");
        let fills = prepared(&case.sequence);
        let size = case.sequence.initial.frame.size;
        for tile in TileSize::ALL {
            let what = format!("{}, T{}", case.name, tile.pixels());
            let mut r = fresh();
            let mut cpu = CpuRenderer::new();
            let _ = r.completed();
            let ids = rasterize_all(&mut r, &fills);
            let cpu_ids = rasterize_all(&mut cpu, &fills);
            let queries = |r: &MetalRenderer, newest: TimelineValue| {
                let c = r.completed();
                for id in ids.values() {
                    if let Some(v) = r.ready_at(*id).expect("held") {
                        assert!(v <= newest, "{what}: ready-at {v:?} above {newest:?}");
                    }
                }
                r.wait_until(c);
                assert!(r.ready_at(RasterId(u32::MAX - 1)).is_err(), "{what}");
            };
            queries(&r, TimelineValue::ZERO);
            let mut want = Target::new(size);
            let mut newest = TimelineValue::ZERO;
            let mut tokens = Vec::new();
            for (k, scene) in case.sequence.scenes().enumerate() {
                let damage = if k == 0 {
                    vec![Rect::of_surface(size)]
                } else {
                    scene.frame.damage.clone()
                };
                let mut cpu_frame = scene.to_frame(&cpu_ids).expect("every fill held");
                cpu_frame.damage.clone_from(&damage);
                cpu.render(&cpu_frame, tile, &mut want).expect("cpu render");
                let mut frame = scene.to_frame(&ids).expect("every fill held");
                frame.damage.clone_from(&damage);
                queries(&r, newest);
                let token = r.render_in_place(&frame, tile, &damage).expect("in place");
                newest = token.value();
                queries(&r, newest);
                if let Some(v) = ids.values().find_map(|id| r.ready_at(*id).expect("held")) {
                    r.wait_until(v);
                }
                queries(&r, newest);
                let _ = token.value();
                tokens.push(token);
                if k % 2 == 1 {
                    let token = tokens.last().expect("a token");
                    let got = Target::from_bytes(size, token.pixels());
                    let cmp = compare_exact(&got, &want);
                    assert!(cmp.equal(), "{what}, frame {k}: differs from cpu: {cmp}");
                    queries(&r, newest);
                }
            }
            let token = tokens.last().expect("a token");
            r.wait_until(token.value());
            let got = Target::from_bytes(size, token.pixels());
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{what}, last frame: differs from cpu: {cmp}");
            println!(
                "{what}: {} frames in place with the queries between every step equal cpu",
                tokens.len()
            );
        }
    }

    // -------------------------------------------- raster_value probes

    /// Repetitions of [`raster_value_probe`], each on a fresh renderer.
    const PROBE_REPS: usize = 4;

    /// 64 rectangles, flushed and waited for; a long frame in place, not
    /// waited for; three of four released, so that a second frame, behind
    /// the first on the queue, carries a compaction; then all but
    /// four released, all learned, so that `flush()` compacts again
    /// while the first compaction has not begun.
    ///
    /// Mutations caught: the wait for the table left out of
    /// `settle_for_compaction`.
    fn two_compactions() {
        const REPS: usize = 5;
        let size = SurfaceSize::new(1024, 1024);
        let list: Vec<PreparedFill> = (0..64)
            .map(|i| {
                let (x, y) = ((1024 - i) * 32, (1024 - 8 * i) * 32);
                let sides = vec![Segment::new(0, 0, 0, y), Segment::new(x, y, x, 0)];
                fill(sides, FillRule::NonZero)
            })
            .collect();
        let mut cpu = CpuRenderer::new();
        let want: Vec<_> = list
            .iter()
            .map(|f| {
                let id = cpu.rasterize(f).expect("cpu rasterize");
                cpu.raster_value(id).expect("cpu value")
            })
            .collect();
        let mut in_flight = 0;
        for rep in 0..REPS {
            let mut r = fresh();
            let ids = r.rasterize_all(&list).expect("the fills rasterize");
            r.flush();
            let release = |r: &mut MetalRenderer, which: &dyn Fn(usize) -> bool| {
                for (_, id) in ids.iter().enumerate().filter(|(i, _)| which(*i)) {
                    r.release(*id).expect("release");
                }
            };
            // The sizes are learned, so the releases fold at once.
            r.wait_until(ready("two compactions", &r, ids[0]).expect("flushed"));
            let mut long = frame_of(&[ids[0]; 400], size);
            long.instances[0].color = Color::new(200, 0, 0, 255);
            let long = r
                .render_in_place(&long, T16, &long.damage.clone())
                .expect("in place");
            release(&mut r, &|i| i % 4 != 0);
            assert_eq!(r.pool_log().compactions, 0, "compacted early");
            let short = frame_of(&[ids[0]], size);
            let token = r
                .render_in_place(&short, T16, &short.damage.clone())
                .expect("in place");
            assert_eq!(r.pool_log().compactions, 1, "the frame compacts");
            // The four kept are the first four rows of the first table,
            // which the second's four rows would overwrite.
            release(&mut r, &|i| i % 4 == 0 && i >= 16);
            let c0 = r.completed();
            in_flight += usize::from(c0 < long.value());
            r.flush();
            assert_eq!(r.pool_log().compactions, 2, "the flush compacts again");
            println!(
                "rep {rep}: the long frame {:?}, the compacting one {:?}, completed before \
                 the flush {c0:?}",
                long.value(),
                token.value()
            );
            for (i, id) in ids.iter().enumerate().take(16).step_by(4) {
                let got = r.raster_value(*id).expect("raster_value");
                assert!(got == want[i], "rep {rep}: fill {i} differs from cpu's");
            }
            long.wait();
            token.wait();
        }
        assert!(in_flight > 0, "the long frame never ran at the flush");
    }

    /// R, one fill of the Glyph scene, flushed and waited for; with
    /// `compact`, every other raster released, so that the next flush
    /// compacts the pool; then one fill queued and a frame naming R and it
    /// rendered in place, not waited for (value w, its flush joined). Then
    /// `wait_until(ready_at(R))` and `raster_value(R)`: completed is read
    /// before and after. The design's `ready_at` is "the value after which
    /// the raster can be read", so after that wait nothing `raster_value`
    /// needs may be in flight: the case fails if completed was below w at
    /// `raster_value`'s entry, which then returned only once w completed.
    fn raster_value_probe(compact: bool) {
        let case = scene("Glyph");
        let fills = prepared(&case.sequence);
        let size = case.sequence.initial.frame.size;
        let what = format!(
            "{}, R flushed, {} then a frame in place not waited for",
            case.name,
            if compact {
                "the rest released (a compaction due)"
            } else {
                "nothing released"
            }
        );
        let keep_fill = *fills.keys().next().expect("a fill");
        let new_fill = fills.values().nth(1).expect("a second fill").clone();
        let mut cpu = CpuRenderer::new();
        let cpu_keep = cpu.rasterize(&fills[&keep_fill]).expect("cpu rasterize");
        let mut blocked = 0;
        for rep in 0..PROBE_REPS {
            let mut r = fresh();
            let ids = rasterize_all(&mut r, &fills);
            r.flush();
            let keep = ids[&keep_fill];
            let v1 = ready(&what, &r, keep).expect("flushed");
            if compact {
                for (f, id) in &ids {
                    if *f != keep_fill {
                        r.release(*id).expect("release");
                    }
                }
                assert_eq!(r.pool_log().compactions, 0, "{what}: compacted early");
            }
            let new = r.rasterize(&new_fill).expect("rasterize");
            let frame = frame_of(&[keep, new], size);
            let token = r
                .render_in_place(&frame, T16, &frame.damage.clone())
                .expect("in place");
            let w = token.value();
            let compactions = r.pool_log().compactions;
            if compact {
                assert_eq!(compactions, 1, "{what}: the render's flush compacts");
            }
            let ra = ready(&what, &r, keep).expect("held");
            if compact {
                assert_eq!(ra, w, "{what}: R's ready-at the compacting frame's");
            } else {
                assert_eq!(ra, v1, "{what}: R's ready-at kept");
                assert!(ra < w, "{what}: R's ready-at {ra:?}, the render's {w:?}");
            }
            r.wait_until(ra);
            let c0 = r.completed();
            let start = tally();
            let got = r.raster_value(keep).expect("raster_value");
            let waits = tally().since(start).waits;
            let c1 = r.completed();
            assert!(
                got == cpu.raster_value(cpu_keep).expect("cpu value"),
                "{what}: R's value differs from cpu's"
            );
            if compact {
                assert!(
                    c1 >= w,
                    "{what}: R read before the compaction {w:?} completed ({c1:?})"
                );
            }
            let in_flight = c0 < w;
            blocked += usize::from(in_flight && c1 >= w);
            println!(
                "{what}, rep {rep}: ready_at(R) {ra:?}, frame {w:?}, compactions {compactions}; \
                 completed at raster_value's entry {c0:?}, after {c1:?}; Tally waits {waits}"
            );
            token.wait();
        }
        println!(
            "{what}: raster_value waited for the frame in flight in {blocked} of {PROBE_REPS}"
        );
        assert_eq!(
            blocked, 0,
            "{what}: after wait_until(ready_at(R)), raster_value(R) waited for a later \
             command buffer in flight in {blocked} of {PROBE_REPS} repetitions"
        );
    }
}
