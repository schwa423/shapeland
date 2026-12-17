// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lifetime of `MetalRenderer`'s GPU objects, as a case
//! of the GPU harness (`harness`, described in `gpu.rs`): in a child
//! process under API and shader validation, killed at its timeout, run
//! only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise
//! printing a skip line and passing.
//!
//! Many renderers are made, used and dropped in one process, on a thread
//! whose autorelease pool is never drained, as a caller that knows
//! nothing of Objective-C does. Each renderer's command queue holds a GPU
//! context, and a process has a limited number: a dropped renderer whose
//! queue stays alive (held, for example, by an autoreleased encoder that
//! holds its command buffer) uses one up for good, and after a few
//! hundred the GPU fails command buffers with an internal error. The
//! case keeps a weak reference to every renderer's queue and requires
//! that, after each renderer is dropped, at most [`LIVE_BOUND`] of them
//! are alive. Making a renderer also returns objects autoreleased
//! (compiling the kernels, about 0.6 MB without validation and 3.8 MB
//! with it per renderer); the case requires the process's resident
//! memory to grow by at most [`RSS_BOUND_KB`] from renderer
//! [`RSS_FROM`] to the last.
//!
//! Mutations checked: with the autorelease pools of
//! `metal::compute_encoder` and `MetalSorter`'s `compute_encoder`
//! removed, the case fails at renderer 2 with 2 live queues; with the
//! pools of `MetalRenderer::with_stages` and `MetalSorter::new` removed,
//! it fails on resident memory.

mod common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// Renderers made and dropped.
#[cfg(target_os = "macos")]
const RENDERERS: usize = 300;
/// The most queues of dropped renderers that may be alive at once.
#[cfg(target_os = "macos")]
const LIVE_BOUND: usize = 1;
/// The renderer after which resident memory is first read, once
/// validation's own allocations have levelled off.
#[cfg(target_os = "macos")]
const RSS_FROM: usize = 50;
/// The most resident memory, in KB, may grow from renderer [`RSS_FROM`]
/// to the last: about 60 KB per renderer is measured with the pools,
/// about 3.8 MB without.
#[cfg(target_os = "macos")]
const RSS_BOUND_KB: u64 = 48 * 1024;
/// 300 renderers, each a 12-frame play of a small scene and a batch of
/// three fills, under shader validation: about 30 s at the rates of the
/// repeated runs, with a wide margin.
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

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

/// Dropped renderers free their command queues with no autorelease pool
/// drained by the caller.
#[test]
fn dropped_renderers_free_their_queues() {
    run_in_child("lifetime/renderers", TIMEOUT);
}

/// As [`dropped_renderers_free_their_queues`], with each renderer's batch
/// rasterized (`flush`) before the renderer is dropped.
///
/// Mutation checked: with `flush_queue` leaking a retained command buffer
/// each time it makes one of its own, this case fails at renderer 2 with
/// 2 live queues.
#[test]
fn dropped_renderers_free_their_queues_after_a_flush() {
    run_in_child("lifetime/flushed", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::{PreparedFill, Renderer, TileSize};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_testkit::play::{DamageMode, Reuse};

    use super::common::{generated_cases, play_ok, sequence_fills};
    use super::harness::{NO_DEVICE, PASSED};
    use super::{LIVE_BOUND, RENDERERS, RSS_BOUND_KB, RSS_FROM};

    /// The process's resident memory in KB, as `ps` reports it.
    fn resident_kb() -> u64 {
        let out = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .expect("ps runs");
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .expect("ps prints the resident size")
    }

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        match case {
            "lifetime/renderers" => renderers(),
            "lifetime/flushed" => flushed(),
            _ => panic!("unknown GPU case {case}"),
        }
        println!("{PASSED}: {case}");
    }

    /// Makes [`RENDERERS`] renderers in turn, each playing a small
    /// sequence and queueing three of its fills in one batch, dropped
    /// with the batch still queued, with no autorelease pool drained
    /// here, and bounds the queues left alive.
    fn renderers() {
        let sequence = &generated_cases()[0].sequence;
        let fills: Vec<PreparedFill> = sequence_fills(sequence)
            .values()
            .take(3)
            .map(|fill| spinext_core::prepare(fill).expect("a valid fill"))
            .collect();
        assert_eq!(fills.len(), 3, "the sequence has three fills");
        let mut queues = Vec::with_capacity(RENDERERS);
        let mut rss_from = 0;
        for n in 1..=RENDERERS {
            let what = format!("renderer {n} of {RENDERERS}");
            let mut r = MetalRenderer::with_stages(Stages::All).expect("a Metal device");
            queues.push(r.queue_weak());
            play_ok(
                &what,
                sequence,
                &mut r,
                Reuse::Retain,
                DamageMode::Minimal,
                TileSize::ALL[n % 3],
            );
            let ids = r.rasterize_all(&fills).expect("the fills rasterize");
            assert_eq!(ids.len(), fills.len(), "{what}: one raster per fill");
            drop(r);
            let live = queues.iter().filter(|q| q.is_alive()).count();
            assert!(
                live <= LIVE_BOUND,
                "{what}: {live} queues of dropped renderers alive, more than {LIVE_BOUND}"
            );
            if n == RSS_FROM {
                rss_from = resident_kb();
            }
        }
        let rss = resident_kb();
        let grown = rss.saturating_sub(rss_from);
        println!(
            "{RENDERERS} renderers made and dropped; queues bounded; resident \
             {rss_from} KB after renderer {RSS_FROM}, {rss} KB after the last"
        );
        assert!(
            grown <= RSS_BOUND_KB,
            "resident memory grew {grown} KB from renderer {RSS_FROM} to {RENDERERS}, \
             more than {RSS_BOUND_KB} KB"
        );
    }
    /// Makes [`RENDERERS`] renderers in turn, each playing a small
    /// sequence, then rasterizing three of its fills in one batch with
    /// `flush` before it is dropped, with no autorelease pool drained
    /// here, and bounds the queues left alive.
    fn flushed() {
        let sequence = &generated_cases()[0].sequence;
        let fills: Vec<PreparedFill> = sequence_fills(sequence)
            .values()
            .take(3)
            .map(|fill| spinext_core::prepare(fill).expect("a valid fill"))
            .collect();
        assert_eq!(fills.len(), 3, "the sequence has three fills");
        let mut queues = Vec::with_capacity(RENDERERS);
        for n in 1..=RENDERERS {
            let what = format!("flushed renderer {n} of {RENDERERS}");
            let mut r = MetalRenderer::with_stages(Stages::All).expect("a Metal device");
            queues.push(r.queue_weak());
            play_ok(
                &what,
                sequence,
                &mut r,
                Reuse::Retain,
                DamageMode::Minimal,
                TileSize::ALL[n % 3],
            );
            let ids = r.rasterize_all(&fills).expect("the fills rasterize");
            assert_eq!(ids.len(), fills.len(), "{what}: one raster per fill");
            assert_eq!(r.queued_fills(), 3, "{what}: the batch is queued");
            r.flush();
            assert_eq!(r.queued_fills(), 0, "{what}: the flush took the batch");
            drop(r);
            let live = queues.iter().filter(|q| q.is_alive()).count();
            assert!(
                live <= LIVE_BOUND,
                "{what}: {live} queues of dropped renderers alive, more than {LIVE_BOUND}"
            );
        }
        println!("{RENDERERS} flushed renderers made and dropped; queues bounded");
    }
}
