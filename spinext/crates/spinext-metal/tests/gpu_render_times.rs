// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The renderer's seams for the timing harness (design/009, "The
//! window": H1 and H2), as cases of the GPU harness (`harness`,
//! described in `gpu.rs`): in a child process under API and shader
//! validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing. Every case renders the Glyph multi-app scene, as
//! `gpu_frame_cost.rs` builds it.
//!
//! H1, the probe's `RenderTimes` with the command buffer's GPU start and
//! end times:
//!
//! - N steady `render()` calls give N entries, oldest first, each inside
//!   the host time span of its call, start below end, `gpu_seconds`
//!   exactly `gpu_end - gpu_start`, each starting at or after the end of
//!   the one before, `in_place` false (and so for `render_unchecked()`);
//!   entries once taken are not returned again.
//! - N `render_in_place()` calls, each followed by its token's wait:
//!   the same, the span ending when the wait returned, `in_place` true.
//! - A render in place taken at once, before its wait: returned if its
//!   command buffer had completed before the take, not returned if it
//!   had not completed after it, and returned by the take after its
//!   wait otherwise; an in-place render followed by a `render()` is
//!   returned with it, oldest first.
//! - A frame carrying a flush (a full redraw) has a longer GPU span than
//!   the steady frame after it, through `render()` and in place.
//! - The probe adds no wait and no read to a render in place whose times
//!   are taken after each wait; it adds the 4 bytes per pass of key
//!   counts its docs name to a `render()`, and to a render in place that
//!   reclaims a frame slot whose entry is still open.
//!
//! H2: the target buffer an `InPlace` lends holds, after the token's
//! wait, the bytes of `InPlace::pixels()`, on the whole-surface first
//! frame and after each windowed-damage frame of the scene's
//! interactions; the device the renderer hands out is that buffer's
//! device.
//!
//! The host clock: the entries' times are host seconds on the clock of
//! `CACurrentMediaTime`, which is Mach absolute time converted to
//! seconds. The cases read `mach_absolute_time()` and convert it with
//! `mach_timebase_info` (`ticks × numer / denom` nanoseconds), so both
//! sides are the same clock in the same unit; a comparison allows
//! [`cases::EPS`], 1 ns, for the rounding of the two conversions to
//! `f64` seconds, below one tick (41.7 ns on Apple silicon).

mod common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_alone, run_in_child};

/// A few dozen renders of the Glyph scene under shader validation.
const TIMEOUT: Duration = Duration::from_secs(5 * 60);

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

/// N steady renders through `render()`: one entry each, oldest first,
/// inside its call's host span, `gpu_seconds = gpu_end - gpu_start`,
/// not in place; then a `render_unchecked()`, not in place.
///
/// Mutations checked: `gpu_start` and `gpu_end` swapped in
/// `Probe::times()` fails this test (start not below end); the entries
/// of `render()` pushed newest first (`insert(0, ..)` in
/// `Probe::record()`) fails it (render 0's end after its call returned).
/// Not caught here: `gpu_end` taken as `gpu_start + 1e-3`, which stays
/// inside each 2 ms call's span; `render_times_flush_is_longer` catches
/// it.
#[test]
fn render_times_of_render() {
    run_in_child("render_times/render", TIMEOUT);
}

/// N renders in place, each followed by its wait: one entry each, as for
/// `render()`, ending before the wait returned, in place.
///
/// Mutations checked: `render_in_place()` recording no entry (no
/// `probe.open()`) fails this test (0 entries); `gpu_start` and `gpu_end`
/// swapped fails it.
#[test]
fn render_times_in_place() {
    run_in_child("render_times/in_place", TIMEOUT);
}

/// When an in-place render's entry becomes visible to
/// `take_render_times()`, as its docs promise.
///
/// Mutations checked: `render_in_place()` recording no entry fails this
/// test (no entry over the two takes); the entries of `render()` pushed
/// newest first fails it (the `render()` entry before the in-place one).
#[test]
fn render_times_in_place_visibility() {
    run_in_child("render_times/in_place_visibility", TIMEOUT);
}

/// A frame carrying a flush has a longer GPU span than the steady frame
/// after it.
///
/// Mutations checked: `gpu_end` taken as `gpu_start + 1e-3` in
/// `Probe::times()` fails this test (equal spans); `render_in_place()`
/// recording no entry fails it (no entries in place); start and end
/// swapped fails it; the entries of `render()` pushed newest first fails
/// it (the steady entry taken as the flush's).
///
/// It runs alone (`harness::Share::Alone`): it compares two GPU spans,
/// which another child's GPU work could lengthen.
#[test]
fn render_times_flush_is_longer() {
    run_alone("render_times/flush", TIMEOUT);
}

/// A render in place whose command buffer completed before the take,
/// seen by polling `is_complete()` without waiting: the take itself
/// completes its entry, waiting for nothing.
///
/// Mutation checked: `Probe::take()` treating every open entry as still
/// open (never completing one itself, so that only a reclaim does) fails
/// this test: the take returns an earlier render's entry, completed when
/// its frame slot was reclaimed, whose start is before the call.
#[test]
fn render_times_completed_before_the_take() {
    run_in_child("render_times/completed_before_take", TIMEOUT);
}

/// The probe adds no wait and no read beyond what its docs name.
///
/// Mutation checked: `render_in_place()` recording no entry fails this
/// test (the open entries' key counts not read on reclaiming).
#[test]
fn render_times_add_no_wait() {
    run_in_child("render_times/no_added_wait", TIMEOUT);
}

/// The borrowed target buffer holds the token's pixels, and the device
/// handed out is the buffer's.
///
/// Mutation checked: `in_place_buffer()` handing out another buffer of
/// the token's (its first pass's counts buffer; only this test reads
/// what the hook hands out) fails this test (128 bytes, below the
/// surface's).
#[test]
fn in_place_buffer_and_device() {
    run_in_child("render_times/buffer", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use objc2_metal::{MTLBuffer, MTLDevice, MTLResource};
    use spinext_core::{Frame, PreparedFill, RasterId, Rect, Renderer, Target, TileSize};
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, tally};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{FrameLog, Hooks, RenderTimes};
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::scene::FillId;

    use super::common::{multiapp_cases, sequence_fills};
    use super::harness::{NO_DEVICE, PASSED};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        match case {
            "render_times/render" => render(),
            "render_times/in_place" => in_place(),
            "render_times/in_place_visibility" => in_place_visibility(),
            "render_times/flush" => flush(),
            "render_times/no_added_wait" => no_added_wait(),
            "render_times/completed_before_take" => completed_before_take(),
            "render_times/buffer" => buffer(),
            _ => panic!("unknown GPU case {case}"),
        }
        println!("{PASSED}: {case}");
    }

    /// Renders in each timed sequence.
    const N: usize = 8;

    /// The tile size of every case.
    const TILE: TileSize = TileSize::T16;

    /// The slack of a comparison between a host time read here and an
    /// entry's time: the rounding of two conversions of Mach ticks to
    /// `f64` seconds, below one tick. Not a timing tolerance.
    pub const EPS: f64 = 1e-9;

    unsafe extern "C" {
        fn mach_absolute_time() -> u64;
        fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
    }

    /// The host time now, in seconds, on the clock of
    /// `CACurrentMediaTime`: Mach absolute time × numer / denom
    /// nanoseconds.
    fn host_seconds() -> f64 {
        let mut base = [0u32; 2];
        // SAFETY: `base` is as large as `mach_timebase_info_data_t`
        // (numer, denom: two `uint32_t`) and writable.
        let rc = unsafe { mach_timebase_info(&mut base) };
        assert_eq!(rc, 0, "mach_timebase_info");
        assert!(base[1] != 0, "a timebase with denominator 0");
        // SAFETY: no arguments, no preconditions.
        let ticks = unsafe { mach_absolute_time() };
        ticks as f64 * f64::from(base[0]) / f64::from(base[1]) / 1e9
    }

    /// The Glyph multi-app case's sequence (its first frame and three of
    /// interaction) and its prepared fills.
    fn glyph() -> (Sequence, BTreeMap<FillId, PreparedFill>) {
        let case = multiapp_cases(None)
            .into_iter()
            .find(|c| c.name.contains("Glyph"))
            .expect("the Glyph scene");
        let fills = sequence_fills(&case.sequence)
            .into_iter()
            .map(|(id, fill)| (id, spinext_core::prepare(&fill).expect("a valid fill")))
            .collect();
        (case.sequence, fills)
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

    /// The Glyph scene's first frame, damaged whole, on a fresh renderer
    /// that holds its fills, and the ids.
    fn glyph_scene() -> (MetalRenderer, Frame, BTreeMap<FillId, RasterId>) {
        let (sequence, fills) = glyph();
        let mut r = MetalRenderer::new().expect("a Metal device");
        let ids = rasterize_all(&mut r, &fills);
        let mut frame = sequence.initial.to_frame(&ids).expect("every fill held");
        frame.damage = vec![Rect::of_surface(frame.size)];
        (r, frame, ids)
    }

    /// Renders `frame` through `render()` and returns the host times read
    /// just before the call and just after it returned.
    fn timed_render(r: &mut MetalRenderer, frame: &Frame) -> (f64, f64) {
        let mut target = Target::new(frame.size);
        let before = host_seconds();
        r.render(frame, TILE, &mut target).expect("render");
        (before, host_seconds())
    }

    /// Renders `frame` in place with its own damage, waits, and returns
    /// the host times read just before the call and just after the wait
    /// returned.
    fn timed_in_place(r: &mut MetalRenderer, frame: &Frame) -> (f64, f64) {
        let before = host_seconds();
        let token = r
            .render_in_place(frame, TILE, &frame.damage)
            .expect("render in place");
        token.wait();
        (before, host_seconds())
    }

    /// Requires `entries` to be one per span of `spans`, in order: each
    /// entry's GPU start at or after its span's start and its GPU end at
    /// or before its span's end, start below end, `gpu_seconds` exactly
    /// `gpu_end - gpu_start` (the docs state no rounding), each start at
    /// or after the previous entry's end, and `in_place` as given.
    #[track_caller]
    fn assert_entries(what: &str, entries: &[RenderTimes], spans: &[(f64, f64)], in_place: bool) {
        assert_eq!(
            entries.len(),
            spans.len(),
            "{what}: one entry per render: {entries:?}"
        );
        for (k, (e, &(before, after))) in entries.iter().zip(spans).enumerate() {
            let what = format!("{what}, render {k}");
            println!(
                "{what}: host span [{before:.9}, {after:.9}], GPU [{:.9}, {:.9}], {:.6} ms",
                e.gpu_start,
                e.gpu_end,
                1e3 * e.gpu_seconds
            );
            assert_eq!(e.in_place, in_place, "{what}: the entry point: {e:?}");
            assert!(
                e.gpu_start < e.gpu_end,
                "{what}: the GPU start is not below the end: {e:?}"
            );
            assert!(
                e.gpu_start >= before - EPS,
                "{what}: the GPU start {:.9} is before the call {before:.9}",
                e.gpu_start
            );
            assert!(
                e.gpu_end <= after + EPS,
                "{what}: the GPU end {:.9} is after the call returned {after:.9}",
                e.gpu_end
            );
            assert_eq!(
                e.gpu_seconds,
                e.gpu_end - e.gpu_start,
                "{what}: gpu_seconds is not gpu_end - gpu_start: {e:?}"
            );
            assert!(e.marks.is_none(), "{what}: marks without stages: {e:?}");
            if k > 0 {
                let prev = &entries[k - 1];
                assert!(
                    e.gpu_start >= prev.gpu_end,
                    "{what}: starts at {:.9}, before the previous entry's end {:.9}",
                    e.gpu_start,
                    prev.gpu_end
                );
            }
        }
    }

    /// The Glyph scene rendered twice (the first carries the flush), then
    /// a probe set and N steady renders through `render()`, taken at
    /// once: the entries of [`assert_entries`], not in place; a second
    /// take is empty. Then a `render_unchecked()`: one entry, not in
    /// place, inside its call's span.
    fn render() {
        let (mut r, frame, _) = glyph_scene();
        timed_render(&mut r, &frame);
        timed_render(&mut r, &frame);
        assert!(r.take_render_times().is_empty(), "entries without a probe");
        r.set_probe(false).expect("a probe");
        let spans: Vec<(f64, f64)> = (0..N).map(|_| timed_render(&mut r, &frame)).collect();
        let entries = r.take_render_times();
        assert_entries("Glyph, render()", &entries, &spans, false);
        assert!(
            r.take_render_times().is_empty(),
            "entries taken are returned again"
        );

        let mut target = Target::new(frame.size);
        let before = host_seconds();
        let error = r.render_unchecked(&frame, TILE, &mut target);
        let after = host_seconds();
        assert_eq!(error, 0, "render_unchecked: the error word");
        let entries = r.take_render_times();
        assert_entries(
            "Glyph, render_unchecked()",
            &entries,
            &[(before, after)],
            false,
        );
    }

    /// As [`render`], through `render_in_place()` each followed by its
    /// token's wait, the span ending when the wait returned: the entries
    /// are in place.
    fn in_place() {
        let (mut r, frame, _) = glyph_scene();
        timed_in_place(&mut r, &frame);
        timed_in_place(&mut r, &frame);
        r.set_probe(false).expect("a probe");
        let spans: Vec<(f64, f64)> = (0..N).map(|_| timed_in_place(&mut r, &frame)).collect();
        let entries = r.take_render_times();
        assert_entries("Glyph, render_in_place()", &entries, &spans, true);
        assert!(
            r.take_render_times().is_empty(),
            "entries taken are returned again"
        );
    }

    /// A render in place, its times taken at once, before its wait, five
    /// times: the take returns its one entry if the token was complete
    /// before the take, none if it was still not complete after the take
    /// (checked without waiting, as `take_render_times()` checks), and
    /// the take after the wait returns what the first did not, so that
    /// each render has exactly one entry. Of the five, at least one is
    /// not complete when taken (as `gpu_frame_cost.rs`'s
    /// `in_place_returns_early` finds of five renders), so the case
    /// where the entry is held back is met.
    ///
    /// Then an in-place render left unwaited, followed by a `render()`:
    /// one take returns both, the in-place one first.
    fn in_place_visibility() {
        let (mut r, frame, _) = glyph_scene();
        timed_in_place(&mut r, &frame);
        timed_in_place(&mut r, &frame);
        r.set_probe(false).expect("a probe");
        let mut held_back = 0;
        for k in 0..5 {
            let what = format!("Glyph, render in place {k} taken before its wait");
            let token = r
                .render_in_place(&frame, TILE, &frame.damage)
                .expect("render in place");
            let complete_before = token.is_complete();
            let first = r.take_render_times();
            let complete_after = token.is_complete();
            token.wait();
            let second = r.take_render_times();
            println!(
                "{what}: complete before {complete_before}, after {complete_after}; \
                 {} entries, then {}",
                first.len(),
                second.len()
            );
            if complete_before {
                assert_eq!(first.len(), 1, "{what}: completed, not returned: {first:?}");
            }
            if !complete_after {
                assert!(
                    first.is_empty(),
                    "{what}: returned before it completed: {first:?}"
                );
                held_back += 1;
            }
            assert_eq!(
                first.len() + second.len(),
                1,
                "{what}: one entry over the two takes: {first:?}; {second:?}"
            );
            assert!(
                first.iter().chain(&second).all(|e| e.in_place),
                "{what}: {first:?}; {second:?}"
            );
        }
        assert!(
            held_back > 0,
            "every render in place was complete when taken; the held-back case was not met"
        );

        let what = "Glyph, a render in place then a render()";
        let token = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render in place");
        let mut target = Target::new(frame.size);
        r.render(&frame, TILE, &mut target).expect("render");
        let entries = r.take_render_times();
        println!("{what}: {entries:?}");
        let kinds: Vec<bool> = entries.iter().map(|e| e.in_place).collect();
        assert_eq!(
            kinds,
            [true, false],
            "{what}: both, oldest first: {entries:?}"
        );
        token.wait();
        assert!(
            r.take_render_times().is_empty(),
            "{what}: returned again after the wait"
        );
    }

    /// For each entry point: the Glyph scene's full redraw (every raster
    /// released, the fills rasterized again, a whole-surface render that
    /// carries their flush), then the same frame again (steady). The
    /// flush's entry has more GPU seconds than the steady one's: the
    /// flush's rasterizing is in its command buffer.
    fn flush() {
        let (sequence, fills) = glyph();
        for in_place in [false, true] {
            let what = format!("Glyph, full redraw, in place {in_place}");
            let mut r = MetalRenderer::new().expect("a Metal device");
            let mut ids = rasterize_all(&mut r, &fills);
            let to_frame = |ids: &BTreeMap<FillId, RasterId>| {
                let mut frame = sequence.initial.to_frame(ids).expect("every fill held");
                frame.damage = vec![Rect::of_surface(frame.size)];
                frame
            };
            let render = |r: &mut MetalRenderer, frame: &Frame| {
                if in_place {
                    timed_in_place(r, frame);
                } else {
                    timed_render(r, frame);
                }
            };
            // Warm: the first flush, and both frame slots used.
            let frame = to_frame(&ids);
            for _ in 0..3 {
                render(&mut r, &frame);
            }
            r.set_probe(false).expect("a probe");
            for round in 0..3 {
                for id in ids.values() {
                    r.release(*id).expect("release");
                }
                ids = rasterize_all(&mut r, &fills);
                let frame = to_frame(&ids);
                render(&mut r, &frame);
                let flush = r.flush_log();
                assert_eq!(
                    flush.fills as usize,
                    fills.len(),
                    "{what}, round {round}: the render carried the flush: {flush:?}"
                );
                render(&mut r, &frame);
                let entries = r.take_render_times();
                assert_eq!(entries.len(), 2, "{what}, round {round}: {entries:?}");
                let (full, steady) = (&entries[0], &entries[1]);
                println!(
                    "{what}, round {round}: full redraw {:.6} ms, steady {:.6} ms",
                    1e3 * full.gpu_seconds,
                    1e3 * steady.gpu_seconds
                );
                assert!(
                    full.gpu_seconds > steady.gpu_seconds,
                    "{what}, round {round}: the flush's frame is not longer: \
                     {full:?}; steady {steady:?}"
                );
            }
        }
    }

    /// How long [`completed_before_take`] polls for its render to
    /// complete before it fails.
    const POLL: std::time::Duration = std::time::Duration::from_secs(5);

    /// On the Glyph scene with both frame slots used by renders in place
    /// and a probe set: a steady render in place whose times are taken
    /// after its wait gives the reference `(waits_made, bytes_read_back)`.
    /// Then a render in place is issued and `is_complete()` polled (it
    /// does not wait), sleeping 1 ms between polls, up to [`POLL`]; then
    /// the take returns exactly its entry: in place, start below end,
    /// both inside the host span from just before the call to just after
    /// the poll saw it complete. The take waits for nothing and reads
    /// only the entry's key counts (4 bytes per pass), as the thread's
    /// `metal::tally()` counts every wait and read (the frame log is the
    /// last render's, not the take's, so it cannot show this). The
    /// token's wait and a second take then return nothing, and the next
    /// two steady renders in place (the second reclaims the polled
    /// render's frame slot, its entry already complete) report the
    /// reference.
    fn completed_before_take() {
        let (mut r, frame, _) = glyph_scene();
        let damage = frame.damage.clone();
        let steady = |r: &mut MetalRenderer| -> (u32, u64) {
            let token = r
                .render_in_place(&frame, TILE, &damage)
                .expect("render in place");
            let log = r.frame_log();
            token.wait();
            r.take_render_times();
            (log.waits_made, log.bytes_read_back)
        };
        for _ in 0..2 {
            timed_in_place(&mut r, &frame);
        }
        r.set_probe(false).expect("a probe");
        for _ in 0..2 {
            steady(&mut r);
        }
        let reference = steady(&mut r);
        let passes = r.key_log().passes.len() as u64;

        let what = "Glyph, a render in place completed before the take";
        let before = host_seconds();
        let token = r
            .render_in_place(&frame, TILE, &damage)
            .expect("render in place");
        let start = std::time::Instant::now();
        let mut polls = 0u32;
        while !token.is_complete() {
            assert!(
                start.elapsed() < POLL,
                "{what}: not complete after {POLL:?} of polling ({polls} polls)"
            );
            polls += 1;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let after = host_seconds();
        println!(
            "{what}: complete after {:.3} ms, {polls} polls",
            1e3 * (after - before)
        );
        let counted = tally();
        let entries = r.take_render_times();
        let take = tally().since(counted);
        assert_entries(what, &entries, &[(before, after)], true);
        assert_eq!(take.waits, 0, "{what}: the take waited: {take:?}");
        assert_eq!(
            take.bytes_read,
            4 * passes,
            "{what}: the take read more than the key counts of {passes} passes: {take:?}"
        );
        token.wait();
        assert!(
            r.take_render_times().is_empty(),
            "{what}: returned again after the wait"
        );
        for k in 0..2 {
            assert_eq!(
                steady(&mut r),
                reference,
                "{what}: steady render {k} after it: (waits made, bytes read back)"
            );
        }
    }

    /// `(waits_made, bytes_read_back, waits)` of `log`.
    fn reads(log: FrameLog) -> (u32, u64, u32) {
        (log.waits_made, log.bytes_read_back, log.waits)
    }

    /// Steady renders in place, each waited for, on the Glyph scene with
    /// both frame slots last used by renders in place: with the probe
    /// off; with it on and the times taken after each wait (the same
    /// waits made and bytes read back: the probe adds none); with it on
    /// and nothing taken (each render reclaims a frame slot whose entry
    /// is open, and reads its key counts: 4 bytes per pass more, the
    /// same waits). Then a steady `render()`: with the probe, 4 bytes
    /// per pass more (its key counts), the same waits.
    fn no_added_wait() {
        let (mut r, frame, _) = glyph_scene();
        let damage = frame.damage.clone();
        let steady_in_place = |r: &mut MetalRenderer, take: bool| -> (u32, u64, u32) {
            let token = r
                .render_in_place(&frame, TILE, &damage)
                .expect("render in place");
            let log = r.frame_log();
            token.wait();
            if take {
                r.take_render_times();
            }
            reads(log)
        };
        // Both frame slots used by renders in place, waited for.
        for _ in 0..2 {
            steady_in_place(&mut r, false);
        }
        let passes = r.key_log().passes.len() as u64;
        assert_eq!(passes, 1, "the Glyph scene's passes at T16, whole");

        let off: Vec<_> = (0..4).map(|_| steady_in_place(&mut r, false)).collect();
        println!("probe off, in place: {off:?}");
        assert!(off.iter().all(|&x| x == off[0]), "steady: {off:?}");

        r.set_probe(false).expect("a probe");
        // Both frame slots' last renders recorded and taken.
        for _ in 0..2 {
            steady_in_place(&mut r, true);
        }
        let taken: Vec<_> = (0..4).map(|_| steady_in_place(&mut r, true)).collect();
        println!("probe on, taken after each wait: {taken:?}");
        for log in &taken {
            assert_eq!(
                *log, off[0],
                "probe on, times taken after each wait: (waits made, bytes read back, waits)"
            );
        }

        // Both frame slots' last renders recorded and left open.
        for _ in 0..2 {
            steady_in_place(&mut r, false);
        }
        let open: Vec<_> = (0..4).map(|_| steady_in_place(&mut r, false)).collect();
        println!("probe on, nothing taken: {open:?}");
        let (waits_made, bytes, waits) = off[0];
        for log in &open {
            assert_eq!(
                *log,
                (waits_made, bytes + 4 * passes, waits),
                "probe on, an open entry reclaimed: (waits made, bytes read back, waits)"
            );
        }
        r.take_render_times();

        r.clear_probe();
        let mut target = Target::new(frame.size);
        r.render(&frame, TILE, &mut target).expect("render");
        r.render(&frame, TILE, &mut target).expect("render");
        let plain = reads(r.frame_log());
        r.set_probe(false).expect("a probe");
        r.render(&frame, TILE, &mut target).expect("render");
        let probed = reads(r.frame_log());
        println!("render(): probe off {plain:?}, on {probed:?}");
        assert_eq!(
            probed,
            (plain.0, plain.1 + 4 * passes, plain.2),
            "render(): the probe adds its key counts only"
        );
    }

    /// The bytes of the buffer `token` lends, the surface's 4 × W × H.
    fn lent_bytes(r: &MetalRenderer, token: &spinext_metal::renderer::InPlace) -> Vec<u8> {
        let buffer = r.in_place_buffer(token);
        let len = 4 * token.size().width as usize * token.size().height as usize;
        assert!(
            buffer.length() >= len,
            "the lent buffer holds {} bytes, below the surface's {len}",
            buffer.length()
        );
        // SAFETY: the buffer is shared storage (the renderer reads it on
        // the CPU through the token), at least `len` bytes long (checked
        // above), and no GPU work writes it: the token was waited for
        // and no render was issued since.
        unsafe { std::slice::from_raw_parts(buffer.contents().as_ptr().cast::<u8>(), len) }.to_vec()
    }

    /// The Glyph scene's first frame damaged whole, then its three
    /// interaction frames with their own (windowed) damage, each in place
    /// and waited for: the lent buffer's bytes equal `pixels()`; each
    /// interaction frame changes some pixel, so the bytes compared are
    /// that frame's. The device handed out is the lent buffer's, by
    /// pointer and by registry ID.
    fn buffer() {
        let (sequence, fills) = glyph();
        let mut r = MetalRenderer::new().expect("a Metal device");
        let ids = rasterize_all(&mut r, &fills);
        let size = sequence.initial.frame.size;
        let mut previous: Option<Vec<u8>> = None;
        for (k, scene) in sequence.scenes().enumerate() {
            let what = format!("Glyph, frame {k}");
            let mut frame = scene.to_frame(&ids).expect("every fill held");
            if k == 0 {
                frame.damage = vec![Rect::of_surface(size)];
            } else {
                assert!(
                    !frame.damage.is_empty() && frame.damage != vec![Rect::of_surface(size)],
                    "{what}: a windowed damage: {:?}",
                    frame.damage
                );
            }
            let token = r
                .render_in_place(&frame, TILE, &frame.damage)
                .expect("render in place");
            token.wait();
            let lent = lent_bytes(&r, &token);
            let pixels = token.pixels();
            assert_eq!(pixels.len(), 4 * size.width as usize * size.height as usize);
            let differ = lent.iter().zip(&pixels).filter(|(a, b)| a != b).count();
            assert!(
                lent == pixels,
                "{what}: the lent buffer differs from pixels() in {differ} bytes"
            );
            if let Some(p) = &previous {
                assert!(p != &pixels, "{what}: the frame changed no pixel");
            }
            previous = Some(pixels);

            let buffer = r.in_place_buffer(&token);
            let device = r.device();
            let of_buffer = buffer.device();
            assert!(
                std::ptr::eq(&*of_buffer, device),
                "{what}: the device handed out is not the buffer's"
            );
            assert_eq!(
                of_buffer.registryID(),
                device.registryID(),
                "{what}: registry IDs"
            );
        }
    }
}
