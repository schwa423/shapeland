// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step f0 of design/019 (sections 6 and 7, "Steps" row f0): `FlushLog`'s
//! two new fields and the probe's flush times, as cases of the GPU
//! harness (`harness`, described in `gpu.rs`): each in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing. Every case uses the Glyph multi-app scene's fills,
//! as `gpu_render_times.rs` builds them.
//!
//! - `flush_log_has_no_early_flush`: the renderer before f2 makes no
//!   early flush, so on every flush `early` and `early_deferred` are 0
//!   and the log is today's: a render's joined flush (every fill, at
//!   least one chain, no command buffer of its own), a `flush()` that
//!   finds nothing queued (the empty log, as today: section 7), a
//!   `flush_no_wait` (one command buffer of its own) and the flush
//!   `raster_value()` makes.
//! - `flush_times_one_entry_per_flush`: under a probe, one `FlushTimes`
//!   entry per flush committed in a command buffer of its own
//!   (`flush_no_wait`, `flush()`, `raster_value()`'s), in commit order
//!   (values strictly increasing), `early` false, its `committed` inside
//!   the host span of its call, `cpu_seconds` positive and at most that
//!   span, its GPU start and end inside the host span from the call to
//!   the wait for it, start below end; the last entry's value the
//!   raster's `ready_at`; a second take empty (drained). A render's
//!   joined flush adds no entry; a render after the waited flushes
//!   starts on the GPU at or after the last entry's end (the clock of
//!   `RenderTimes::gpu_start`).
//! - `flush_times_poll_without_waiting`: an unwaited `flush_no_wait`
//!   taken at once, five times: returned if `completed()` had reached
//!   its value before the take, not returned if it had not after it;
//!   exactly one entry over the take and the one after `wait_until`.
//! - `flush_times_need_a_probe`: no entry without a probe, none for a
//!   flush made before the probe was set, none after `clear_probe`.
//!
//! The cases that the renderer before f0 fails (every take reaches the
//! skeleton's `todo!()`) are ignored `f0`; the builder of f0 removes the
//! attribute. `flush_log_has_no_early_flush` passes on the skeleton.
//!
//! READING: design/019 section 6 says `cpu_seconds` is "wall time of the
//! flush_queue call that made it"; the case bounds it by the host span
//! of the public call around that `flush_queue` call and requires it
//! positive, nothing finer.

mod common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A few batches and renders of the Glyph scene under shader validation.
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

/// No early flush before f2: `early` and `early_deferred` 0 on every
/// flush, every log as today's.
///
/// Mutation checked: `early: 1` written into `flush_log()`'s result
/// (`batch_hooks.rs`) fails this test.
#[test]
fn flush_log_has_no_early_flush() {
    run_in_child("flush_times/no_early", TIMEOUT);
}

/// One entry per own-buffer flush, in commit order, drained, on the
/// render's clock; none for a render's joined flush.
#[test]
#[ignore = "f0"]
fn flush_times_one_entry_per_flush() {
    run_in_child("flush_times/per_flush", TIMEOUT);
}

/// The take polls once and waits for nothing: an entry is returned once
/// its command buffer has completed, exactly once.
#[test]
#[ignore = "f0"]
fn flush_times_poll_without_waiting() {
    run_in_child("flush_times/poll", TIMEOUT);
}

/// Entries are recorded only while a probe is set.
#[test]
#[ignore = "f0"]
fn flush_times_need_a_probe() {
    run_in_child("flush_times/probe", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;
    use std::time::Instant;

    use spinext_core::{Frame, PreparedFill, RasterId, Rect, Renderer, TileSize};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{FlushLog, FlushTimes, Hooks};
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
            "flush_times/no_early" => no_early(),
            "flush_times/per_flush" => per_flush(),
            "flush_times/poll" => poll(),
            "flush_times/probe" => probe(),
            _ => panic!("unknown GPU case {case}"),
        }
        println!("{PASSED}: {case}");
    }

    /// The tile size of every case.
    const TILE: TileSize = TileSize::T16;

    /// The slack of a comparison between a host time read here and an
    /// entry's time, as `gpu_render_times.rs`'s: the rounding of two
    /// conversions of Mach ticks to `f64` seconds. Not a timing
    /// tolerance.
    const EPS: f64 = 1e-9;

    unsafe extern "C" {
        fn mach_absolute_time() -> u64;
        fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
    }

    /// The host time now, in seconds, on the clock of
    /// `CACurrentMediaTime`, as `gpu_render_times.rs` reads it.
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

    /// The Glyph multi-app case's sequence and its prepared fills.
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

    /// The Glyph fills as a list, in id order.
    fn fill_list() -> Vec<PreparedFill> {
        glyph().1.into_values().collect()
    }

    /// `list` split into three batches of about equal size.
    fn thirds(list: &[PreparedFill]) -> [Vec<PreparedFill>; 3] {
        let n = list.len().div_ceil(3).max(1);
        let mut it = list.chunks(n).map(<[PreparedFill]>::to_vec);
        let a = it.next().unwrap_or_default();
        let b = it.next().unwrap_or_default();
        let c = it.next().unwrap_or_default();
        assert!(
            !a.is_empty() && !b.is_empty() && !c.is_empty(),
            "the Glyph scene has at least three fills"
        );
        [a, b, c]
    }

    /// Queues `fills` on `r` in one batch.
    fn queue(r: &mut MetalRenderer, fills: &[PreparedFill]) -> Vec<RasterId> {
        r.rasterize_all(fills).expect("the fills rasterize")
    }

    /// The Glyph scene's first frame, damaged whole, naming `ids`.
    fn glyph_frame(sequence: &Sequence, ids: &BTreeMap<FillId, RasterId>) -> Frame {
        let mut frame = sequence.initial.to_frame(ids).expect("every fill held");
        frame.damage = vec![Rect::of_surface(frame.size)];
        frame
    }

    /// Requires `log` to show no early flush.
    #[track_caller]
    fn assert_no_early(what: &str, log: &FlushLog) {
        assert_eq!(log.early, 0, "{what}: early: {log:?}");
        assert_eq!(log.early_deferred, 0, "{what}: early_deferred: {log:?}");
    }

    /// Every kind of flush of today's renderer: `early` and
    /// `early_deferred` 0, the rest of the log as today's.
    fn no_early() {
        let (sequence, fills) = glyph();
        let n = fills.len() as u32;
        let mut r = MetalRenderer::new().expect("a Metal device");
        let list: Vec<PreparedFill> = fills.values().cloned().collect();
        let ids: BTreeMap<FillId, RasterId> =
            fills.keys().copied().zip(queue(&mut r, &list)).collect();
        let frame = glyph_frame(&sequence, &ids);

        // A render's joined flush.
        let token = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render in place");
        token.wait();
        drop(token);
        let log = r.flush_log();
        println!("the render's flush: {log:?}");
        assert_no_early("the render's flush", &log);
        assert_eq!(log.fills, n, "the render's flush: fills");
        assert!(log.chains >= 1, "the render's flush: chains: {log:?}");
        assert_eq!(
            log.command_buffers, 0,
            "the render's flush: its chains are in the render's command buffer"
        );

        // A `flush()` that finds nothing queued: the empty log, as today.
        r.flush();
        assert_eq!(
            r.flush_log(),
            FlushLog::default(),
            "a flush() of an empty queue with no early flush stores the empty log"
        );

        // A `flush_no_wait` of a batch: one command buffer of its own.
        let [a, b, _] = thirds(&list);
        let a_ids = queue(&mut r, &a);
        r.flush_no_wait();
        let log = r.flush_log();
        println!("flush_no_wait: {log:?}");
        assert_no_early("flush_no_wait", &log);
        assert_eq!(log.fills, a.len() as u32, "flush_no_wait: fills");
        assert!(log.chains >= 1, "flush_no_wait: chains: {log:?}");
        assert_eq!(log.command_buffers, 1, "flush_no_wait: command buffers");
        let last = r.ready_at(a_ids[0]).expect("held").expect("committed");
        r.wait_until(last);

        // A `flush()` of a batch.
        queue(&mut r, &b);
        r.flush();
        let log = r.flush_log();
        println!("flush(): {log:?}");
        assert_no_early("flush()", &log);
        assert_eq!(log.fills, b.len() as u32, "flush(): fills");
        assert_eq!(log.command_buffers, 1, "flush(): command buffers");

        // The flush `raster_value()` makes of a queued raster.
        let c_ids = queue(&mut r, &a);
        r.raster_value(c_ids[0]).expect("a value");
        let log = r.flush_log();
        println!("raster_value's flush: {log:?}");
        assert_no_early("raster_value's flush", &log);
        assert_eq!(log.fills, a.len() as u32, "raster_value's flush: fills");
    }

    /// Requires `e` to be an entry of a flush that was not early,
    /// committed inside the host span `[before, after]` (an `Instant`
    /// pair), its CPU time positive and inside that span, and its GPU
    /// times inside the host span `[host_before, host_done]` in seconds,
    /// start below end.
    #[track_caller]
    fn assert_entry(
        what: &str,
        e: &FlushTimes,
        (before, after): (Instant, Instant),
        (host_before, host_done): (f64, f64),
    ) {
        println!(
            "{what}: value {}, cpu {:.6} ms, GPU [{:.9}, {:.9}], host [{host_before:.9}, \
             {host_done:.9}]",
            e.value.get(),
            1e3 * e.cpu_seconds,
            e.gpu_start,
            e.gpu_end
        );
        assert!(!e.early, "{what}: early before f2: {e:?}");
        assert!(
            e.committed >= before && e.committed <= after,
            "{what}: committed outside its call: {e:?}"
        );
        let span = (after - before).as_secs_f64();
        assert!(
            e.cpu_seconds > 0.0 && e.cpu_seconds <= span,
            "{what}: cpu_seconds {} not in (0, {span}]",
            e.cpu_seconds
        );
        assert!(
            e.gpu_start < e.gpu_end,
            "{what}: the GPU start is not below the end: {e:?}"
        );
        assert!(
            e.gpu_start >= host_before - EPS,
            "{what}: the GPU start {:.9} is before the call {host_before:.9}",
            e.gpu_start
        );
        assert!(
            e.gpu_end <= host_done + EPS,
            "{what}: the GPU end {:.9} is after the wait returned {host_done:.9}",
            e.gpu_end
        );
    }

    /// Three own-buffer flushes under a probe, then a render's joined
    /// flush, as the module says.
    fn per_flush() {
        let (sequence, fills) = glyph();
        let list: Vec<PreparedFill> = fills.values().cloned().collect();
        let [a, b, c] = thirds(&list);
        let mut r = MetalRenderer::new().expect("a Metal device");
        r.set_probe(false).expect("a probe");

        // A by flush_no_wait, B by flush(), C by raster_value()'s flush.
        let mut calls: Vec<((Instant, Instant), f64)> = Vec::new();
        let a_ids = queue(&mut r, &a);
        let (h, t) = (host_seconds(), Instant::now());
        r.flush_no_wait();
        calls.push(((t, Instant::now()), h));
        let b_ids = queue(&mut r, &b);
        let (h, t) = (host_seconds(), Instant::now());
        r.flush();
        calls.push(((t, Instant::now()), h));
        let c_ids = queue(&mut r, &c);
        let (h, t) = (host_seconds(), Instant::now());
        r.raster_value(c_ids[0]).expect("a value");
        calls.push(((t, Instant::now()), h));
        let last = r.ready_at(c_ids[0]).expect("held").expect("committed");
        r.wait_until(last);
        let done = host_seconds();

        let entries = r.take_flush_times();
        assert_eq!(
            entries.len(),
            3,
            "one entry per own-buffer flush: {entries:?}"
        );
        for (k, (e, &(span, host_before))) in entries.iter().zip(&calls).enumerate() {
            assert_entry(&format!("flush {k}"), e, span, (host_before, done));
            if k > 0 {
                assert!(
                    e.value > entries[k - 1].value,
                    "flush {k}: not in commit order: {entries:?}"
                );
                assert!(
                    e.committed >= entries[k - 1].committed,
                    "flush {k}: committed before the flush before it"
                );
            }
        }
        assert_eq!(
            entries[2].value, last,
            "the last flush's value is its raster's ready_at"
        );
        assert!(
            r.take_flush_times().is_empty(),
            "entries taken are returned again"
        );

        // A render naming every raster, nothing queued: no flush entry;
        // the render starts after the waited flushes ended.
        let ids: BTreeMap<FillId, RasterId> = fills
            .keys()
            .copied()
            .zip(a_ids.iter().chain(&b_ids).chain(&c_ids).copied())
            .collect();
        let frame = glyph_frame(&sequence, &ids);
        r.take_render_times();
        let token = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render in place");
        token.wait();
        drop(token);
        assert!(
            r.take_flush_times().is_empty(),
            "a render with nothing queued made a flush entry"
        );
        let renders = r.take_render_times();
        assert_eq!(renders.len(), 1, "one render: {renders:?}");
        let flush_end = entries.iter().map(|e| e.gpu_end).fold(f64::MIN, f64::max);
        assert!(
            renders[0].gpu_start >= flush_end - EPS,
            "the render's GPU start {:.9} is before the waited flushes' end {flush_end:.9}: \
             not one clock",
            renders[0].gpu_start
        );

        // A render's joined flush: no entry.
        let more = queue(&mut r, &a);
        let mut ids = ids;
        for (slot, id) in ids.values_mut().zip(&more) {
            *slot = *id;
        }
        let frame = glyph_frame(&sequence, &ids);
        let token = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render in place");
        token.wait();
        drop(token);
        assert!(r.flush_log().chains >= 1, "the render flushed the batch");
        assert!(
            r.take_flush_times().is_empty(),
            "a render's joined flush made an entry"
        );
    }

    /// An unwaited flush taken at once, as the module says.
    fn poll() {
        let list = fill_list();
        let [a, _, _] = thirds(&list);
        let mut r = MetalRenderer::new().expect("a Metal device");
        r.set_probe(false).expect("a probe");
        for k in 0..5 {
            let what = format!("flush_no_wait {k} taken at once");
            let ids = queue(&mut r, &a);
            r.flush_no_wait();
            let v = r.ready_at(ids[0]).expect("held").expect("committed");
            let before = r.completed();
            let first = r.take_flush_times();
            let after = r.completed();
            r.wait_until(v);
            let second = r.take_flush_times();
            println!(
                "{what}: value {}, completed {} before the take, {} after; {} entries, then {}",
                v.get(),
                before.get(),
                after.get(),
                first.len(),
                second.len()
            );
            if before >= v {
                assert_eq!(first.len(), 1, "{what}: completed, not returned: {first:?}");
            }
            if after < v {
                assert!(
                    first.is_empty(),
                    "{what}: returned before it completed: {first:?}"
                );
            }
            assert_eq!(
                first.len() + second.len(),
                1,
                "{what}: one entry over the two takes: {first:?} {second:?}"
            );
            let e = first.iter().chain(&second).next().expect("one entry");
            assert_eq!(e.value, v, "{what}: the entry's value");
            for id in ids {
                r.release(id).expect("held");
            }
        }
    }

    /// No entry without a probe, as the module says.
    fn probe() {
        let list = fill_list();
        let [a, b, c] = thirds(&list);
        let mut r = MetalRenderer::new().expect("a Metal device");

        let ids = queue(&mut r, &a);
        r.flush();
        assert!(r.take_flush_times().is_empty(), "an entry without a probe");
        let v = r.ready_at(ids[0]).expect("held").expect("committed");
        r.wait_until(v);

        // Set after the flush: that flush is not recorded.
        let b_ids = queue(&mut r, &b);
        r.flush_no_wait();
        r.set_probe(false).expect("a probe");
        let v = r.ready_at(b_ids[0]).expect("held").expect("committed");
        r.wait_until(v);
        assert!(
            r.take_flush_times().is_empty(),
            "a flush made before the probe was set was recorded"
        );

        // Cleared: nothing.
        queue(&mut r, &c);
        r.flush();
        r.clear_probe();
        assert!(r.take_flush_times().is_empty(), "entries after clear_probe");
        queue(&mut r, &a);
        r.flush();
        assert!(
            r.take_flush_times().is_empty(),
            "an entry after clear_probe"
        );
    }
}
