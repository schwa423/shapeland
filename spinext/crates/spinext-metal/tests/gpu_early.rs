// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step f2 of design/019 (the renderer's early flushes: sections 1 (T1),
//! 2, 3, 5, 6 and 7, and the testing plan's cases marked f2), as cases of
//! the GPU harness (`harness`, described in `gpu.rs`): each in a child
//! process under API and shader validation, killed at its timeout, run
//! only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise
//! printing a skip line and passing.
//!
//! Every case but `on_by_default` runs a renderer whose piece capacity is
//! forced low with `set_early(true)` (section 1: a forced capacity makes
//! no early flush otherwise), at a capacity that cuts the multi-app scene
//! (Glyph; Line too for Equality) into exactly four chains by capacity
//! alone: three T1s, so three early flushes, and a tail the render
//! carries. Every caller here waits for each frame before the next one's
//! fills, except where a case leaves a frame in flight on purpose, so
//! every count is fixed by the calls (section 2, "Why fixed").
//!
//! Each case names the wrong renderer it catches, from the testing plan's
//! list of mutations:
//!
//! - `equality_glyph`, `equality_line` (Equality): every raster's value
//!   and the frame's pixels are `cpu`'s; the frame's `flush_log()` (the
//!   group's sum) has the `fills`, `chains`, `items`, `dispatches`,
//!   `sorts` and `sort_passes` of the same frame with `set_early(false)`,
//!   `early` 3, `early_deferred` 0 and three command buffers more; after
//!   the batch call the queue holds exactly the last chain (the render's
//!   flush carries it), the early chains' rasters have a `ready_at` and
//!   the last chain's none, a raster of each early chain read before the
//!   render is `cpu`'s; `early_set_bytes` non-zero for sets 0 to 2 and 0
//!   for set 3; under a probe three `FlushTimes` entries, each `early`.
//!   Catches: T1 with the closing fill left in the flush (`chains`, the
//!   queue's length); an early flush writing set 0 (`early_set_bytes`);
//!   its value not given to the pool (`ready_at`, I3 in `raster_value`);
//!   the group's log giving the last flush only (`chains`, `fills`).
//! - `no_wait_after_an_unwaited_frame` (No wait, I9): a frame in flight,
//!   then a batch with one T1: the call counts no `Tally` wait; the early
//!   flush is the next value after the frame's and the next render's the
//!   one after (one command buffer with a value); the flushed raster's
//!   `ready_at` is that value. Catches an early flush that waits (for
//!   the frame, or for a set) or commits more than one valued buffer.
//! - `held_set_defers_the_group` (No wait, `hold_early_set(0, true)`):
//!   `early` 0, `early_deferred` 3, the render carries every chain, no
//!   command buffer of the group's own, pixels `cpu`'s. Catches the
//!   guard ignoring a held set, and early flushes going on after a
//!   deferral.
//! - `chunked_fill_queued_makes_no_early_flush` (No wait, a fill over the
//!   capacity queued): no early flush; the queue keeps every fill until
//!   the render; values and pixels `cpu`'s. Catches the guard ignoring a
//!   queued chunked fill, and a tracker that counts it into the open
//!   chain.
//! - `order_by_reuse` (Order by reuse): frame F in place naming R, not
//!   waited; R released; N, queued next, takes R's header slot and is
//!   flushed early by a T1; frame G. F's and G's pixels are `cpu`'s; the
//!   case fails if F was complete at every repetition's flush. Catches an
//!   early chain that runs before F's reads (section 3's assumption).
//! - `release_before_the_render` (Release before the render): a large
//!   frame, waited; a small batch with one early flush; the large frame's
//!   rasters released (a compaction now due); the render: `FrameLog`'s
//!   `waits` 0 and `PoolLog::compactions` unchanged; the next frame's
//!   flush compacts. Catches the closing flush compacting.
//! - `release_between_two_t1s` (Release between two T1s): a release that
//!   makes a compaction due between the group's first and second T1: the
//!   second early flush is made and compacts nothing. Catches a second
//!   early flush deferred for a compaction (`early`), or compacting.
//! - `growth_in_early_flushes` (Growth): from a pool of one entry, the
//!   early flushes grow it before the render; values and pixels `cpu`'s;
//!   the pool's contents those of the same frame with early flushes off;
//!   a second renderer making the same calls gets the same `PoolLog` and
//!   `flush_log()`.
//! - `compaction_due_at_the_group_start` (a compaction due at the group's
//!   start, carried by its first early flush): compactions + 1 after the
//!   batch call, before the render, and no `Tally` wait in that call; no
//!   further compaction in the render. Catches the compaction moved to
//!   the closing flush, or the first early flush deferred for it.
//! - `refused_batch_after_an_early_flush` (A refused batch): nothing of
//!   it is queued or flushed (no `FlushTimes` entry, the queue's length
//!   unchanged); the group's log after the render has only the first
//!   batch.
//! - `group_log` (The group's log): after the T1s, the queued tail
//!   released, then `flush()`: `chains` 3, `early` 3, the fills of the
//!   three early chains. Catches the group's log giving the last flush
//!   only, and a `flush()` that finds nothing queued storing an empty log.
//! - `tracker_rebuilt_after_a_drop`: after three T1s the queued tail
//!   dropped, then a batch of one chain and one fill more: exactly one T1,
//!   at its last fill (the fourth early flush, set 3), the queue one fill.
//!   Catches the tracker not rebuilt after a drop.
//! - `on_by_default`: at the default capacity, a batch whose bound passes
//!   2^21 at its last fill makes one early flush; with `set_early(false)`
//!   none. Catches early flushes off by default (section 1, "On by
//!   default"), which no other case here sees.
//!
//! Left to f3 (f3-t adds them): `set_tail_floor`, T2, `TAIL_FLOOR`.
//!
//! The cases are ignored `f2`; the builder of f2 removes the attribute.
//! Until then each fails at a skeleton: `set_early` and the other f2
//! hooks are `todo!()`.
//!
//! Where design/019 leaves a reading open, a `READING` comment says how
//! it is read here.
//!
//! READING (pool growth): section 2 makes `PoolLog::grows` fixed for a
//! waiting caller and section 3 lets a flush grow ("per flush, before its
//! chains"), but the design gives no count. The growth case asserts that
//! the early flushes grew the pool before the render, that two renderers
//! making the same calls grow alike, and that the pool's contents are
//! those with early flushes off (section 2: the pool's layout never
//! follows GPU timing; section 7: each chain and raster is today's). It
//! does not compare `grows` with the model's `grows()`.

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// The Glyph scene on two or three renderers, a few renders under
/// shader validation: as `gpu_release.rs`'s Glyph cases, with margin.
const SCENE: Duration = Duration::from_secs(10 * MIN);
/// The Line scene, as `gpu_release.rs`'s Line case.
const LINE: Duration = Duration::from_secs(15 * MIN);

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

/// Equality on the Glyph scene: values, pixels, the group's log as the
/// frame's with early flushes off, three early flushes in sets 0 to 2.
#[test]
#[ignore = "f2"]
fn equality_glyph() {
    run_in_child("early/equality_glyph", SCENE);
}

/// Equality on the Line scene.
#[test]
#[ignore = "f2"]
fn equality_line() {
    run_in_child("early/equality_line", LINE);
}

/// I9: after a frame not waited for, a T1 makes no `Tally` wait and one
/// command buffer.
#[test]
#[ignore = "f2"]
fn no_wait_after_an_unwaited_frame() {
    run_in_child("early/no_wait", SCENE);
}

/// `hold_early_set(0, true)`: every T1 deferred, the render carries every
/// chain.
#[test]
#[ignore = "f2"]
fn held_set_defers_the_group() {
    run_in_child("early/held", SCENE);
}

/// A fill over the capacity queued: no early flush.
#[test]
#[ignore = "f2"]
fn chunked_fill_queued_makes_no_early_flush() {
    run_in_child("early/chunked", SCENE);
}

/// design/014's reuse case with an early flush as the writer.
#[test]
#[ignore = "f2"]
fn order_by_reuse() {
    run_in_child("early/reuse", SCENE);
}

/// A release inside a group leaves the compaction to the next group.
#[test]
#[ignore = "f2"]
fn release_before_the_render() {
    run_in_child("early/release_before_render", SCENE);
}

/// A release between two T1s: the second early flush is made and
/// compacts nothing.
#[test]
#[ignore = "f2"]
fn release_between_two_t1s() {
    run_in_child("early/release_between", SCENE);
}

/// Early flushes grow the pool; the pool's contents are those with early
/// flushes off.
#[test]
#[ignore = "f2"]
fn growth_in_early_flushes() {
    run_in_child("early/growth", SCENE);
}

/// A compaction due at a group's start is carried by its first early
/// flush.
#[test]
#[ignore = "f2"]
fn compaction_due_at_the_group_start() {
    run_in_child("early/compaction_at_start", SCENE);
}

/// A refused batch after an early flush queues and flushes nothing.
#[test]
#[ignore = "f2"]
fn refused_batch_after_an_early_flush() {
    run_in_child("early/refused", SCENE);
}

/// The group's log: the queued tail released, `flush()` keeps the sum
/// of the early flushes.
#[test]
#[ignore = "f2"]
fn group_log() {
    run_in_child("early/group_log", SCENE);
}

/// A drop rebuilds the tracker from the queue.
#[test]
#[ignore = "f2"]
fn tracker_rebuilt_after_a_drop() {
    run_in_child("early/drop_rebuild", SCENE);
}

/// Early flushes are on by default at the default capacity.
#[test]
#[ignore = "f2"]
fn on_by_default() {
    run_in_child("early/on_by_default", SCENE);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;
    use std::ops::Range;

    use objc2::rc::autoreleasepool;
    use spinext_core::{
        Color, FillRule, Frame, PreparedFill, RasterId, Rect, Renderer, Segment, SurfaceSize,
        Target, TileSize, TimelineValue,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, tally};
    use spinext_metal::model::batch::{FillSegments, batch_tables};
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::model::rasterize;
    use spinext_metal::model::timeline::EARLY_SETS;
    use spinext_metal::renderer::testing::{FlushLog, Hooks, PoolLog};
    use spinext_metal::renderer::{InPlace, MetalRenderer};
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::scene::FillId;

    use super::common::{multiapp_cases, sequence_fills};
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{S, fill, instance, rect};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case
            .strip_prefix("early/")
            .unwrap_or_else(|| panic!("GPU case {case}: not an early case"));
        autoreleasepool(|_| match name {
            "equality_glyph" => equality("Glyph"),
            "equality_line" => equality("Line"),
            "no_wait" => no_wait(),
            "held" => held_set(),
            "chunked" => chunked(),
            "reuse" => reuse(),
            "release_before_render" => release_before_render(),
            "release_between" => release_between(),
            "growth" => growth(),
            "compaction_at_start" => compaction_at_start(),
            "refused" => refused(),
            "group_log" => group_log(),
            "drop_rebuild" => drop_rebuild(),
            "on_by_default" => on_by_default(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    const T16: TileSize = TileSize::T16;
    const BACKGROUND: Color = Color::new(10, 10, 10, 255);
    /// The chains of every case's frame (the testing plan's "a full
    /// redraw the plan cuts into four chains"): three T1s.
    const CHAINS: usize = 4;
    /// design/019, Terms ("Chain"): a chain is cut where the fills' piece
    /// bound would pass 2^21, the sort's capacity (`raster::PIECE_CAPACITY`,
    /// private to the crate).
    const PIECE_CAPACITY: u64 = 1 << 21;

    // ---------------------------------------------------------- scenes

    /// A multi-app scene's first frame and its fills, in id order.
    struct Scene {
        name: String,
        sequence: Sequence,
        keys: Vec<FillId>,
        fills: Vec<PreparedFill>,
        /// Each fill's piece bound.
        bounds: Vec<u64>,
        size: SurfaceSize,
    }

    impl Scene {
        /// The multi-app scene whose case name contains `name` ("Glyph",
        /// "Line"), windows not rounded.
        fn load(name: &str) -> Self {
            let case = multiapp_cases(None)
                .into_iter()
                .find(|c| c.name.contains(name))
                .unwrap_or_else(|| panic!("the {name} scene"));
            let prepared: BTreeMap<FillId, PreparedFill> = sequence_fills(&case.sequence)
                .into_iter()
                .map(|(id, f)| (id, spinext_core::prepare(&f).expect("a valid fill")))
                .collect();
            let keys: Vec<FillId> = prepared.keys().copied().collect();
            let fills: Vec<PreparedFill> = prepared.into_values().collect();
            let bounds = fills.iter().map(piece_bound).collect();
            let size = case.sequence.initial.frame.size;
            Self {
                name: case.name,
                sequence: case.sequence,
                keys,
                fills,
                bounds,
                size,
            }
        }

        /// The scene's first frame naming `ids` (one per fill, in id
        /// order), the whole surface damaged.
        fn frame(&self, ids: &[RasterId]) -> Frame {
            assert_eq!(ids.len(), self.keys.len(), "{}: one id per fill", self.name);
            let map: BTreeMap<FillId, RasterId> =
                self.keys.iter().copied().zip(ids.iter().copied()).collect();
            let mut f = self
                .sequence
                .initial
                .to_frame(&map)
                .expect("every fill held");
            f.damage = vec![Rect::of_surface(f.size)];
            f
        }
    }

    /// design/006's piece bound of `f` alone, as the flush sums it.
    fn piece_bound(f: &PreparedFill) -> u64 {
        let segments = rasterize::segments_of(f);
        batch_tables(&[FillSegments {
            segments: &segments,
            rule: rasterize::rule_word(f.rule),
            header: 0,
        }])
        .pieces_bound
    }

    /// The chains `plan_flush` cuts `bounds` into at `capacity` by the
    /// pieces' sum alone (every bound within the capacity).
    fn cut(bounds: &[u64], capacity: u64) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let (mut start, mut sum) = (0, 0);
        for (k, &b) in bounds.iter().enumerate() {
            assert!(b <= capacity, "fill {k} is over the capacity {capacity}");
            if sum + b > capacity {
                out.push(start..k);
                (start, sum) = (k, 0);
            }
            sum += b;
        }
        if start < bounds.len() {
            out.push(start..bounds.len());
        }
        out
    }

    /// A forced capacity and the chains it cuts the scene into.
    struct Plan {
        capacity: u64,
        chains: Vec<Range<usize>>,
    }

    impl Plan {
        /// The fills of the chains before the last (the early ones).
        fn early_fills(&self) -> usize {
            self.chains[CHAINS - 1].start
        }
    }

    /// The smallest capacity that cuts `s` into [`CHAINS`] chains by the
    /// pieces' sum (a chain count that falls as the capacity grows), and
    /// the cut. The count with the key width limit too is checked against
    /// a renderer with early flushes off in [`off_frame`].
    fn plan(s: &Scene) -> Plan {
        let count = |c: u64| cut(&s.bounds, c).len();
        let (mut lo, mut hi) = (
            *s.bounds.iter().max().expect("a fill"),
            s.bounds.iter().sum::<u64>(),
        );
        assert!(
            count(lo) >= CHAINS,
            "{}: {} chains at most",
            s.name,
            count(lo)
        );
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if count(mid) <= CHAINS {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        let chains = cut(&s.bounds, lo);
        assert_eq!(
            chains.len(),
            CHAINS,
            "{}: no capacity cuts it into {CHAINS} chains",
            s.name
        );
        println!(
            "{}: capacity {lo}, chains {:?}",
            s.name,
            chains.iter().map(Range::len).collect::<Vec<_>>()
        );
        Plan {
            capacity: lo,
            chains,
        }
    }

    // ------------------------------------------------------ renderers

    fn fresh() -> MetalRenderer {
        let r = MetalRenderer::new().expect("a Metal device");
        assert_eq!(r.queued_fills(), 0, "a fresh renderer queues nothing");
        r
    }

    /// A fresh renderer at `capacity` with early flushes on.
    fn early(capacity: u64) -> MetalRenderer {
        let mut r = fresh();
        r.force_piece_capacity(capacity as u32);
        r.set_early(true);
        r
    }

    /// `cpu`'s render of `frame` at T16.
    fn cpu_target(cpu: &mut CpuRenderer, frame: &Frame) -> Target {
        let mut t = Target::new(frame.size);
        cpu.render(frame, T16, &mut t).expect("cpu render");
        t
    }

    /// `r.render()` of `frame` equals `want`.
    #[track_caller]
    fn render_equal(what: &str, r: &mut MetalRenderer, frame: &Frame, want: &Target) {
        let mut got = Target::new(frame.size);
        r.render(frame, T16, &mut got)
            .unwrap_or_else(|e| panic!("{what}: render: {e}"));
        let cmp = compare_exact(&got, want);
        assert!(cmp.equal(), "{what}: differs from cpu: {cmp}");
    }

    /// `token`'s pixels equal `want`.
    #[track_caller]
    fn assert_pixels(what: &str, token: &InPlace, want: &Target) {
        let got = Target::from_bytes(token.size(), token.pixels());
        let cmp = compare_exact(&got, want);
        assert!(cmp.equal(), "{what}: differs from cpu: {cmp}");
    }

    /// `r`'s raster `a[k]` has `cpu`'s value of `b[k]`, for each k in
    /// `which`.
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

    /// `r.ready_at(id)`, the id held.
    fn ready(r: &MetalRenderer, id: RasterId) -> Option<TimelineValue> {
        r.ready_at(id).expect("a held raster")
    }

    /// The batch call's early flushes as the queue shows them: every
    /// fill of `flushed` has a `ready_at`, every fill of `queued` none,
    /// and the queue holds exactly `queued`.
    #[track_caller]
    fn assert_split(what: &str, r: &MetalRenderer, flushed: &[RasterId], queued: &[RasterId]) {
        for (k, &id) in flushed.iter().enumerate() {
            assert!(
                ready(r, id).is_some(),
                "{what}: fill {k} of the early chains has no ready_at: not flushed early"
            );
        }
        for (k, &id) in queued.iter().enumerate() {
            assert_eq!(
                ready(r, id),
                None,
                "{what}: fill {k} of the tail has a ready_at: flushed early"
            );
        }
        assert_eq!(
            r.queued_fills() as usize,
            queued.len(),
            "{what}: the queue after the batch call"
        );
    }

    /// The `Tally` waits `f` counts, and its result.
    fn waits_of<T>(f: impl FnOnce() -> T) -> (u64, T) {
        let start = tally();
        let out = f();
        (tally().since(start).waits, out)
    }

    /// The scene's frame with early flushes off at `plan`'s capacity, on a
    /// renderer of its own: its `flush_log()`, which must have the plan's
    /// chains (the key width limit cutting none) and no early flush.
    fn off_frame(s: &Scene, plan: &Plan, want: &Target) -> FlushLog {
        let what = format!("{}, early flushes off", s.name);
        let mut r = fresh();
        r.force_piece_capacity(plan.capacity as u32);
        r.set_early(false);
        let ids = r
            .rasterize_all(&s.fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        assert_eq!(
            r.queued_fills() as usize,
            s.fills.len(),
            "{what}: an early flush"
        );
        render_equal(&what, &mut r, &s.frame(&ids), want);
        let log = r.flush_log();
        assert_eq!(log.chains as usize, CHAINS, "{what}: chains: {log:?}");
        assert_eq!((log.early, log.early_deferred), (0, 0), "{what}: {log:?}");
        log
    }

    /// A renderer at `plan`'s capacity with early flushes on and `cpu`,
    /// both holding the scene's fills, the scene's frame rendered and
    /// waited for: the group closed, every flush complete.
    struct Held {
        r: MetalRenderer,
        cpu: CpuRenderer,
        ids: Vec<RasterId>,
        cpu_ids: Vec<RasterId>,
        /// `cpu`'s render of the scene's frame.
        want: Target,
    }

    fn held(s: &Scene, plan: &Plan) -> Held {
        let mut r = early(plan.capacity);
        let mut cpu = CpuRenderer::new();
        let ids = r.rasterize_all(&s.fills).expect("the fills rasterize");
        let cpu_ids = cpu.rasterize_all(&s.fills).expect("cpu rasterize_all");
        let want = cpu_target(&mut cpu, &s.frame(&cpu_ids));
        render_equal(
            &format!("{}, first frame", s.name),
            &mut r,
            &s.frame(&ids),
            &want,
        );
        Held {
            r,
            cpu,
            ids,
            cpu_ids,
            want,
        }
    }

    /// `fills[range]` then `fills[extra]`: one chain of the plan and the
    /// fill that closes it, so one T1 at the batch's last fill when the
    /// queue is empty before it.
    fn chain_and_one(s: &Scene, range: Range<usize>, extra: usize) -> Vec<PreparedFill> {
        let mut out = s.fills[range].to_vec();
        out.push(s.fills[extra].clone());
        out
    }

    // ------------------------------------------------------- equality

    /// The testing plan's Equality on the scene `name`.
    fn equality(name: &str) {
        let s = Scene::load(name);
        let plan = plan(&s);
        let what = format!("{}, early flushes on", s.name);
        let mut cpu = CpuRenderer::new();
        let cpu_ids = cpu.rasterize_all(&s.fills).expect("cpu rasterize_all");
        let want = cpu_target(&mut cpu, &s.frame(&cpu_ids));
        let off = off_frame(&s, &plan, &want);

        let mut r = early(plan.capacity);
        r.set_probe(false)
            .unwrap_or_else(|e| panic!("{what}: probe: {e}"));
        let ids = r
            .rasterize_all(&s.fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        let split = plan.early_fills();
        assert_split(&what, &r, &ids[..split], &ids[split..]);
        let bytes = r.early_set_bytes();
        for (k, &b) in bytes.iter().enumerate() {
            assert_eq!(
                b > 0,
                k < CHAINS - 1,
                "{what}: early set {k}'s table bytes {b} ({bytes:?})"
            );
        }
        // A raster of each early chain, read before the render: its value
        // was given to the pool at its early flush's commit (I3).
        let firsts: Vec<usize> = plan.chains[..CHAINS - 1].iter().map(|c| c.start).collect();
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, firsts);
        assert_eq!(
            r.queued_fills() as usize,
            s.fills.len() - split,
            "{what}: raster_value of a held raster flushed the queue"
        );

        render_equal(&what, &mut r, &s.frame(&ids), &want);
        let log = r.flush_log();
        let same = |l: &FlushLog| {
            (
                l.fills,
                l.chains,
                l.items,
                l.dispatches,
                l.sorts,
                l.sort_passes,
                l.chunked_fills,
                l.flat_fills,
                l.flat_chains,
            )
        };
        assert_eq!(
            same(&log),
            same(&off),
            "{what}: the group's log against the frame's with early flushes off\n\
             on  {log:?}\noff {off:?}"
        );
        assert_eq!(
            (log.early, log.early_deferred),
            (CHAINS as u32 - 1, 0),
            "{what}: {log:?}"
        );
        // READING: section 7, "command_buffers ... are k - 1 more" in a
        // group of k flushes: three early flushes and the render's, whose
        // chains go into the render's command buffer as today.
        assert_eq!(
            log.command_buffers,
            off.command_buffers + CHAINS as u32 - 1,
            "{what}: command buffers: {log:?}"
        );
        let times = r.take_flush_times();
        assert_eq!(
            times.len(),
            CHAINS - 1,
            "{what}: one FlushTimes entry per early flush, none for the render's: {times:?}"
        );
        assert!(
            times.iter().all(|t| t.early),
            "{what}: an entry not early: {times:?}"
        );
        assert!(
            times.windows(2).all(|w| w[0].value < w[1].value),
            "{what}: entries not in commit order: {times:?}"
        );
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, 0..ids.len());
    }

    // -------------------------------------------------------- no wait

    /// The testing plan's No wait, I9: after a frame in flight, one T1.
    fn no_wait() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let what = format!("{}, a T1 after a frame in flight", s.name);
        let frame = s.frame(&h.ids);
        let f =
            h.r.render_in_place(&frame, T16, &frame.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: F: {e}"));
        let batch = chain_and_one(&s, plan.chains[0].clone(), plan.chains[1].start);
        let (waits, new) = waits_of(|| h.r.rasterize_all(&batch).expect("rasterize_all"));
        let in_flight = !f.is_complete();
        println!("{what}: F in flight after the batch call: {in_flight}");
        assert_eq!(waits, 0, "{what}: Tally waits of the batch call (I9)");
        let n = new.len();
        assert_split(&what, &h.r, &new[..n - 1], &new[n - 1..]);
        let next = TimelineValue::new(f.value().get() + 1);
        for (k, &id) in new[..n - 1].iter().enumerate() {
            assert_eq!(
                ready(&h.r, id),
                Some(next),
                "{what}: fill {k}'s ready_at: the early flush is not the one command buffer \
                 after F"
            );
        }
        assert_pixels(&format!("{what}, F"), &f, &h.want);
        let cpu_new = h.cpu.rasterize_all(&batch).expect("cpu rasterize_all");
        let g = frame_of(&new, s.size);
        let token =
            h.r.render_in_place(&g, T16, &g.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: G: {e}"));
        assert_eq!(
            token.value(),
            TimelineValue::new(next.get() + 1),
            "{what}: G's value: one command buffer with a value between F and G"
        );
        let want_g = cpu_target(&mut h.cpu, &frame_of(&cpu_new, s.size));
        assert_pixels(&format!("{what}, G"), &token, &want_g);
        let log = h.r.flush_log();
        assert_eq!(
            (log.early, log.early_deferred, log.chains),
            (1, 0, 2),
            "{what}: {log:?}"
        );
    }

    /// The testing plan's No wait with `hold_early_set(0, true)`.
    fn held_set() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let what = format!("{}, early set 0 held", s.name);
        h.r.hold_early_set(0, true);
        let ids =
            h.r.rasterize_all(&s.fills)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        assert_split(&what, &h.r, &[], &ids);
        render_equal(&what, &mut h.r, &s.frame(&ids), &h.want);
        let log = h.r.flush_log();
        assert_eq!(
            (
                log.early,
                log.early_deferred,
                log.chains as usize,
                log.command_buffers
            ),
            (0, CHAINS as u32 - 1, CHAINS, 0),
            "{what}: every T1 deferred, the render carrying every chain: {log:?}"
        );
        h.r.hold_early_set(0, false);
        let cpu_ids = h.cpu.rasterize_all(&s.fills).expect("cpu rasterize_all");
        assert_values_cpu(&what, &mut h.r, &ids, &mut h.cpu, &cpu_ids, 0..ids.len());
    }

    /// A fill whose bound exceeds `capacity`: the segments of the scene's
    /// fills from the first, merged into one fill, until it does.
    fn over(s: &Scene, capacity: u64) -> PreparedFill {
        let mut segments: Vec<Segment> = Vec::new();
        for f in &s.fills {
            segments.extend_from_slice(&f.segments);
            let merged = fill(segments.clone(), FillRule::NonZero);
            if piece_bound(&merged) > capacity {
                return merged;
            }
        }
        panic!("{}: the fills merged stay within {capacity}", s.name)
    }

    /// The testing plan's No wait with a fill over the capacity queued
    /// before the T1s.
    ///
    /// READING: section 6, `early_deferred` counts "the T1s ... of the
    /// group at which early flushes were on and none was made": the
    /// chunked fill fails the guard at the first T1 and the deferral
    /// ends the group's early flushes, so all three T1s count.
    fn chunked() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let what = format!("{}, a fill over the capacity queued first", s.name);
        let big = over(&s, plan.capacity);
        let mut batch = vec![big];
        batch.extend(s.fills.iter().cloned());
        let ids =
            h.r.rasterize_all(&batch)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        assert_split(&what, &h.r, &[], &ids);
        let cpu_ids = h.cpu.rasterize_all(&batch).expect("cpu rasterize_all");
        let want = cpu_target(&mut h.cpu, &frame_of(&cpu_ids, s.size));
        render_equal(&what, &mut h.r, &frame_of(&ids, s.size), &want);
        let log = h.r.flush_log();
        assert_eq!(
            (
                log.early,
                log.early_deferred,
                log.chunked_fills,
                log.chains as usize
            ),
            (0, CHAINS as u32 - 1, 1, CHAINS),
            "{what}: {log:?}"
        );
        assert_values_cpu(&what, &mut h.r, &ids, &mut h.cpu, &cpu_ids, 0..ids.len());
    }

    // --------------------------------------------------- order by reuse

    /// Repetitions of [`reuse`].
    const REUSE_REPS: usize = 4;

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

    /// `frame` at surface `size` with an instance of `extra` on top, the
    /// whole surface damaged.
    fn with_extra(frame: &Frame, extra: RasterId, size: SurfaceSize) -> Frame {
        const ADDED: Color = Color::new(230, 40, 160, 255);
        let mut f = frame.clone();
        f.size = size;
        f.instances.push(instance(extra, 0, 0, ADDED, 0));
        f.damage = vec![Rect::of_surface(size)];
        f
    }

    /// The testing plan's Order by reuse (design/014's tl4 case, as
    /// `gpu_release.rs`'s `release_and_reuse`, with an early flush as the
    /// writer): R, a copy of the scene's first fill, flushed and learned;
    /// F, the scene's frame with R on top, in place, not waited for; R
    /// released (learned, so it folds and its slot is free); N, a solid
    /// rectangle away from R, queued one fill at a time (`rasterize`)
    /// ahead of the scene's fills from the first until the one that
    /// passes the capacity: N takes R's slot (the last released) and the
    /// T1 flushes it early, F still running (checked after the batch:
    /// required in at least one repetition); G, the frame with N in place
    /// of R, at a surface 16 pixels wider so that F's target keeps F's
    /// pixels. F's and G's pixels are `cpu`'s.
    fn reuse() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let wider = SurfaceSize::new(s.size.width + 16, s.size.height);
        let base = s.frame(&h.ids);
        let cpu_base = s.frame(&h.cpu_ids);
        let r_fill = s.fills[0].clone();
        let n_fill = solid_away_from(pixel_box(&r_fill), s.size);
        // N and the scene's fills from the first, up to the one whose bound
        // takes the open chain past the capacity.
        let mut sum = piece_bound(&n_fill);
        let mut batch = vec![n_fill];
        for (k, f) in s.fills.iter().enumerate() {
            batch.push(f.clone());
            sum += s.bounds[k];
            if sum > plan.capacity {
                break;
            }
        }
        assert!(sum > plan.capacity, "{}: the batch makes no T1", s.name);
        let mut running = 0;
        for rep in 0..REUSE_REPS {
            let what = format!("{}, repetition {rep}", s.name);
            let raster = h.r.rasterize(&r_fill).expect("rasterize R");
            let cpu_raster = h.cpu.rasterize(&r_fill).expect("cpu rasterize R");
            h.r.flush();
            let f = with_extra(&base, raster, s.size);
            let token_f =
                h.r.render_in_place(&f, T16, &f.damage.clone())
                    .unwrap_or_else(|e| panic!("{what}: F: {e}"));
            h.r.release(raster)
                .unwrap_or_else(|e| panic!("{what}: release of R: {e}"));
            let want_f = cpu_target(&mut h.cpu, &with_extra(&cpu_base, cpu_raster, s.size));
            h.cpu.release(cpu_raster).expect("cpu release");
            let new: Vec<RasterId> = batch
                .iter()
                .map(|f| h.r.rasterize(f).expect("rasterize"))
                .collect();
            let in_flight = !token_f.is_complete();
            running += usize::from(in_flight);
            let m = new.len();
            assert_split(&what, &h.r, &new[..m - 1], &new[m - 1..]);
            let cpu_new: Vec<RasterId> = batch
                .iter()
                .map(|f| h.cpu.rasterize(f).expect("cpu rasterize"))
                .collect();
            let g = with_extra(&base, new[0], wider);
            let token_g =
                h.r.render_in_place(&g, T16, &g.damage.clone())
                    .unwrap_or_else(|e| panic!("{what}: G: {e}"));
            let want_g = cpu_target(&mut h.cpu, &with_extra(&cpu_base, cpu_new[0], wider));
            assert_pixels(&format!("{what}, F"), &token_f, &want_f);
            assert_pixels(&format!("{what}, G"), &token_g, &want_g);
            for (&id, &cpu_id) in new.iter().zip(&cpu_new) {
                h.r.release(id).expect("release");
                h.cpu.release(cpu_id).expect("cpu release");
            }
            println!("{what}: F in flight after the early flush: {in_flight}");
        }
        assert!(
            running > 0,
            "{}: F was complete after every early flush ({REUSE_REPS} repetitions): the case \
             shows nothing",
            s.name
        );
    }

    // ------------------------------------------------------- releases

    /// The testing plan's Release before the render: the scene's frame
    /// (the large one) rendered and waited; a small batch with one T1
    /// (the scene's first chain and one fill: a quarter of the scene);
    /// every raster of the large frame released, which makes a
    /// compaction due at once (its holes outweigh the small batch, learned
    /// or not); the small frame rendered in place: no blocking wait, no
    /// compaction; waited; the next frame's flush (nothing queued)
    /// compacts.
    fn release_before_render() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let what = format!("{}, a release inside the group", s.name);
        let batch = chain_and_one(&s, plan.chains[0].clone(), plan.chains[1].start);
        let new = h.r.rasterize_all(&batch).expect("rasterize_all");
        let n = new.len();
        assert_split(&what, &h.r, &new[..n - 1], &new[n - 1..]);
        let cpu_new = h.cpu.rasterize_all(&batch).expect("cpu rasterize_all");
        let compactions = h.r.pool_log().compactions;
        for (&id, &cpu_id) in h.ids.iter().zip(&h.cpu_ids) {
            h.r.release(id).expect("release");
            h.cpu.release(cpu_id).expect("cpu release");
        }
        let small = frame_of(&new, s.size);
        let want = cpu_target(&mut h.cpu, &frame_of(&cpu_new, s.size));
        let token =
            h.r.render_in_place(&small, T16, &small.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: render: {e}"));
        let frame_log = h.r.frame_log();
        assert_eq!(
            frame_log.waits, 0,
            "{what}: the render blocked: {frame_log:?}"
        );
        assert_eq!(
            h.r.pool_log().compactions,
            compactions,
            "{what}: the closing flush compacted: {:?}",
            h.r.pool_log()
        );
        let log = h.r.flush_log();
        assert_eq!(
            (log.early, log.chains),
            (1, 2),
            "{what}: the group's log: {log:?}"
        );
        assert_pixels(&what, &token, &want);
        let next = format!("{what}, the next frame");
        let token =
            h.r.render_in_place(&small, T16, &small.damage.clone())
                .unwrap_or_else(|e| panic!("{next}: render: {e}"));
        assert_eq!(
            h.r.pool_log().compactions,
            compactions + 1,
            "{next}: the next group's first flush did not compact: {:?}",
            h.r.pool_log()
        );
        assert_pixels(&next, &token, &want);
        assert_values_cpu(&next, &mut h.r, &new, &mut h.cpu, &cpu_new, 0..n);
    }

    /// The testing plan's Release between two T1s: the scene's frame
    /// rendered and waited; a batch with one T1 (the first chain and the
    /// second's first fill); every raster of the scene released (a
    /// compaction due); a batch with the next T1 (the rest of the second
    /// chain and the third's first fill): the second early flush is made
    /// and compacts nothing; the render compacts nothing; the next frame's
    /// flush does.
    ///
    /// READING (both release cases): the testing plan's "render:
    /// `FrameLog::waits` 0" is read for `render_in_place`, since a
    /// `render()` counts the wait for its own command buffer there.
    fn release_between() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let what = format!("{}, a release between two T1s", s.name);
        let [a, b, c, _] = [0, 1, 2, 3].map(|k| plan.chains[k].clone());
        let first = s.fills[a.start..=b.start].to_vec();
        let second = s.fills[b.start + 1..=c.start].to_vec();
        let ids_1 = h.r.rasterize_all(&first).expect("rasterize_all");
        let m = ids_1.len();
        assert_split(
            &format!("{what}, first T1"),
            &h.r,
            &ids_1[..m - 1],
            &ids_1[m - 1..],
        );
        let compactions = h.r.pool_log().compactions;
        for (&id, &cpu_id) in h.ids.iter().zip(&h.cpu_ids) {
            h.r.release(id).expect("release");
            h.cpu.release(cpu_id).expect("cpu release");
        }
        let (waits, ids_2) = waits_of(|| h.r.rasterize_all(&second).expect("rasterize_all"));
        assert_eq!(
            waits, 0,
            "{what}: Tally waits of the second batch call (I9)"
        );
        let held_ids: Vec<RasterId> = ids_1.iter().chain(&ids_2).copied().collect();
        let k = held_ids.len();
        assert_split(
            &format!("{what}, second T1"),
            &h.r,
            &held_ids[..k - 1],
            &held_ids[k - 1..],
        );
        assert_eq!(
            h.r.pool_log().compactions,
            compactions,
            "{what}: the second early flush compacted: {:?}",
            h.r.pool_log()
        );
        let mut cpu_ids = h.cpu.rasterize_all(&first).expect("cpu rasterize_all");
        cpu_ids.extend(h.cpu.rasterize_all(&second).expect("cpu rasterize_all"));
        let small = frame_of(&held_ids, s.size);
        let want = cpu_target(&mut h.cpu, &frame_of(&cpu_ids, s.size));
        let token =
            h.r.render_in_place(&small, T16, &small.damage.clone())
                .unwrap_or_else(|e| panic!("{what}: render: {e}"));
        assert_eq!(h.r.frame_log().waits, 0, "{what}: {:?}", h.r.frame_log());
        assert_eq!(
            h.r.pool_log().compactions,
            compactions,
            "{what}: the closing flush compacted"
        );
        let log = h.r.flush_log();
        assert_eq!(
            (log.early, log.early_deferred, log.chains),
            (2, 0, 3),
            "{what}: the group's log: {log:?}"
        );
        assert_pixels(&what, &token, &want);
        let next = format!("{what}, the next frame");
        let token =
            h.r.render_in_place(&small, T16, &small.damage.clone())
                .unwrap_or_else(|e| panic!("{next}: render: {e}"));
        assert_eq!(
            h.r.pool_log().compactions,
            compactions + 1,
            "{next}: the next group's first flush did not compact"
        );
        assert_pixels(&next, &token, &want);
        assert_values_cpu(&next, &mut h.r, &held_ids, &mut h.cpu, &cpu_ids, 0..k);
    }

    // ------------------------------------------ growth and compaction

    /// What [`grown_frame`] returns: the `PoolLog` after the batch call
    /// and after the render, the group's log, and the pool.
    struct Grown {
        after_batch: PoolLog,
        after_render: PoolLog,
        log: FlushLog,
        pool: PoolBuffers,
    }

    /// One run of [`growth`]: the scene's frame from a pool of one entry
    /// and one row word, early flushes on.
    fn grown_frame(
        s: &Scene,
        plan: &Plan,
        want: &Target,
        cpu: (&mut CpuRenderer, &[RasterId]),
    ) -> Grown {
        let what = format!("{}, from a pool of one entry", s.name);
        let mut r = fresh();
        r.force_pool_capacity(1, 1);
        r.force_piece_capacity(plan.capacity as u32);
        r.set_early(true);
        let ids = r
            .rasterize_all(&s.fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        let split = plan.early_fills();
        assert_split(&what, &r, &ids[..split], &ids[split..]);
        let after_batch = r.pool_log();
        assert!(
            after_batch.grows > 0,
            "{what}: no early flush grew the pool: {after_batch:?}"
        );
        render_equal(&what, &mut r, &s.frame(&ids), want);
        let after_render = r.pool_log();
        let log = r.flush_log();
        assert_eq!(
            (log.early, log.chains as usize),
            (CHAINS as u32 - 1, CHAINS),
            "{what}: {log:?}"
        );
        let (cpu, cpu_ids) = cpu;
        assert_values_cpu(&what, &mut r, &ids, cpu, cpu_ids, 0..ids.len());
        Grown {
            after_batch,
            after_render,
            log,
            pool: r.pool(),
        }
    }

    /// Growth: the early flushes grow the pool (section 3: growth per
    /// flush, before its chains); see the file's READING on growth.
    fn growth() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut cpu = CpuRenderer::new();
        let cpu_ids = cpu.rasterize_all(&s.fills).expect("cpu rasterize_all");
        let want = cpu_target(&mut cpu, &s.frame(&cpu_ids));
        let a = grown_frame(&s, &plan, &want, (&mut cpu, &cpu_ids));
        let b = grown_frame(&s, &plan, &want, (&mut cpu, &cpu_ids));
        assert_eq!(
            (a.after_batch, a.after_render, a.log),
            (b.after_batch, b.after_render, b.log),
            "{}: two renderers making the same calls grow differently",
            s.name
        );
        let mut off = fresh();
        off.force_pool_capacity(1, 1);
        off.force_piece_capacity(plan.capacity as u32);
        off.set_early(false);
        let ids = off.rasterize_all(&s.fills).expect("rasterize_all");
        render_equal(
            &format!("{}, early flushes off", s.name),
            &mut off,
            &s.frame(&ids),
            &want,
        );
        let want_pool = off.pool();
        assert!(
            a.pool == want_pool,
            "{}: the pool differs from the one with early flushes off",
            s.name
        );
    }

    /// A compaction due at the group's start, carried by its first early
    /// flush: the scene's frame rendered and waited; three rasters of
    /// every four released (learned: they fold at once, and the holes
    /// exceed the live size); the scene's fills queued again: the batch
    /// call compacts once and counts no `Tally` wait (the settling needs
    /// none: every flush is complete); the render compacts nothing more.
    fn compaction_at_start() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let what = format!("{}, a compaction due at the group's start", s.name);
        let mut live = Vec::new();
        for (k, (&id, &cpu_id)) in h.ids.iter().zip(&h.cpu_ids).enumerate() {
            if k % 4 == 0 {
                live.push((id, cpu_id));
                continue;
            }
            h.r.release(id).expect("release");
            h.cpu.release(cpu_id).expect("cpu release");
        }
        let compactions = h.r.pool_log().compactions;
        let (waits, ids) = waits_of(|| h.r.rasterize_all(&s.fills).expect("rasterize_all"));
        let split = plan.early_fills();
        assert_split(&what, &h.r, &ids[..split], &ids[split..]);
        assert_eq!(waits, 0, "{what}: Tally waits of the batch call");
        assert_eq!(
            h.r.pool_log().compactions,
            compactions + 1,
            "{what}: the first early flush did not compact: {:?}",
            h.r.pool_log()
        );
        render_equal(&what, &mut h.r, &s.frame(&ids), &h.want);
        assert_eq!(
            h.r.pool_log().compactions,
            compactions + 1,
            "{what}: the render compacted again"
        );
        let log = h.r.flush_log();
        assert_eq!(
            (log.early, log.early_deferred),
            (CHAINS as u32 - 1, 0),
            "{what}: {log:?}"
        );
        let cpu_ids = h.cpu.rasterize_all(&s.fills).expect("cpu rasterize_all");
        assert_values_cpu(&what, &mut h.r, &ids, &mut h.cpu, &cpu_ids, 0..ids.len());
        let (kept, cpu_kept): (Vec<RasterId>, Vec<RasterId>) = live.into_iter().unzip();
        assert_values_cpu(&what, &mut h.r, &kept, &mut h.cpu, &cpu_kept, 0..kept.len());
    }

    // ------------------------------------------------ refused batch

    /// A fill with a vertex beyond 2^20 subpixels at `(x, y)`.
    fn invalid_fill(x: i32, y: i32) -> PreparedFill {
        fill(
            vec![Segment::new(0, 0, 64, 64), Segment::new(64, 64, x, y)],
            FillRule::NonZero,
        )
    }

    /// A refused batch after an early flush: a batch with one T1 (the
    /// first chain and one fill); then the second and third chains with
    /// an invalid fill last, refused: the queue is as before, no flush was
    /// committed (no `FlushTimes` entry), and the render's group log has
    /// the first batch's fills and chains only.
    fn refused() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let what = format!("{}, a refused batch after an early flush", s.name);
        h.r.set_probe(false)
            .unwrap_or_else(|e| panic!("{what}: probe: {e}"));
        let batch = chain_and_one(&s, plan.chains[0].clone(), plan.chains[1].start);
        let new = h.r.rasterize_all(&batch).expect("rasterize_all");
        let n = new.len();
        assert_split(&what, &h.r, &new[..n - 1], &new[n - 1..]);
        h.r.wait_until(ready(&h.r, new[0]).expect("flushed early"));
        let before = h.r.take_flush_times();
        assert_eq!(
            before.len(),
            1,
            "{what}: the first batch's flushes: {before:?}"
        );
        let mut bad = s.fills[plan.chains[1].start..plan.chains[3].start].to_vec();
        bad.push(invalid_fill(1 << 21, 0));
        assert!(
            h.r.rasterize_all(&bad).is_err(),
            "{what}: the batch with an invalid fill was accepted"
        );
        assert_eq!(
            h.r.queued_fills(),
            1,
            "{what}: the refused batch queued fills"
        );
        let cpu_new = h.cpu.rasterize_all(&batch).expect("cpu rasterize_all");
        let want = cpu_target(&mut h.cpu, &frame_of(&cpu_new, s.size));
        render_equal(&what, &mut h.r, &frame_of(&new, s.size), &want);
        // The render waited for its command buffer, so for every flush
        // committed before it; its own joined flush has no entry.
        let after = h.r.take_flush_times();
        assert!(
            after.is_empty(),
            "{what}: the refused batch flushed: {after:?}"
        );
        let log = h.r.flush_log();
        assert_eq!(
            (
                log.fills as usize,
                log.chains,
                log.early,
                log.early_deferred
            ),
            (n, 2, 1, 0),
            "{what}: the group's log: {log:?}"
        );
        assert_values_cpu(&what, &mut h.r, &new, &mut h.cpu, &cpu_new, 0..n);
    }

    // ------------------------------------------------- the group's log

    /// The testing plan's The group's log: on a fresh renderer, the
    /// scene's fills (three T1s); the tail, still queued, released
    /// (dropped); `flush()`, which finds nothing queued: its log is the
    /// group's, `chains` 3 and `early` 3, the fills of the three early
    /// chains (section 7: "keeps the group's sum and its last chains").
    fn group_log() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let what = format!("{}, the tail released, then flush()", s.name);
        let mut r = early(plan.capacity);
        let mut cpu = CpuRenderer::new();
        let ids = r.rasterize_all(&s.fills).expect("rasterize_all");
        let cpu_ids = cpu.rasterize_all(&s.fills).expect("cpu rasterize_all");
        let split = plan.early_fills();
        assert_split(&what, &r, &ids[..split], &ids[split..]);
        for (&id, &cpu_id) in ids[split..].iter().zip(&cpu_ids[split..]) {
            r.release(id).expect("release of a queued fill");
            cpu.release(cpu_id).expect("cpu release");
        }
        assert_eq!(r.queued_fills(), 0, "{what}: the tail not dropped");
        r.flush();
        let log = r.flush_log();
        assert_eq!(
            (
                log.fills as usize,
                log.chains as usize,
                log.early,
                log.early_deferred
            ),
            (split, CHAINS - 1, CHAINS as u32 - 1, 0),
            "{what}: {log:?}"
        );
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, 0..split);
    }

    /// The tracker rebuilt after a drop (section 1): on a renderer whose
    /// scene frame was rendered and waited, the scene's fills queued again
    /// (three T1s, early sets 0 to 2); the tail, still queued, dropped;
    /// then the first chain and the second's first fill: exactly one T1,
    /// at that last fill (a tracker still holding the dropped tail would
    /// cut at the batch's first fill), the group's fourth early flush,
    /// writing set 3. The render then carries the one fill: the group's
    /// log has `early` 4 and five chains.
    fn drop_rebuild() {
        let s = Scene::load("Glyph");
        let plan = plan(&s);
        let mut h = held(&s, &plan);
        let what = format!("{}, the tail dropped, then a batch", s.name);
        let ids = h.r.rasterize_all(&s.fills).expect("rasterize_all");
        let cpu_ids = h.cpu.rasterize_all(&s.fills).expect("cpu rasterize_all");
        let split = plan.early_fills();
        assert_split(&what, &h.r, &ids[..split], &ids[split..]);
        for (&id, &cpu_id) in ids[split..].iter().zip(&cpu_ids[split..]) {
            h.r.release(id).expect("release of a queued fill");
            h.cpu.release(cpu_id).expect("cpu release");
        }
        let batch = chain_and_one(&s, plan.chains[0].clone(), plan.chains[1].start);
        let new = h.r.rasterize_all(&batch).expect("rasterize_all");
        let n = new.len();
        assert_split(&what, &h.r, &new[..n - 1], &new[n - 1..]);
        let bytes = h.r.early_set_bytes();
        assert!(
            bytes.iter().all(|&b| b > 0),
            "{what}: the fourth early flush did not write set 3: {bytes:?}"
        );
        let cpu_new = h.cpu.rasterize_all(&batch).expect("cpu rasterize_all");
        let held_ids: Vec<RasterId> = ids[..split].iter().chain(&new).copied().collect();
        let cpu_held: Vec<RasterId> = cpu_ids[..split].iter().chain(&cpu_new).copied().collect();
        let want = cpu_target(&mut h.cpu, &frame_of(&cpu_held, s.size));
        render_equal(&what, &mut h.r, &frame_of(&held_ids, s.size), &want);
        let log = h.r.flush_log();
        assert_eq!(
            (log.early, log.early_deferred, log.chains as usize),
            (EARLY_SETS as u32, 0, CHAINS + 1),
            "{what}: {log:?}"
        );
        assert_values_cpu(
            &what,
            &mut h.r,
            &held_ids,
            &mut h.cpu,
            &cpu_held,
            0..held_ids.len(),
        );
    }

    // ------------------------------------------------- on by default

    /// R20's largest coordinate.
    const M: i32 = 1 << 20;

    /// A triangle over the whole of R20's range (`gpu_batch.rs`'s).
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

    /// Section 1, "On by default": at the default capacity, copies of the
    /// huge triangle until their bound passes 2^21 at the last: one T1,
    /// one early flush, the last copy queued; `flush()` then gives the
    /// group's log, `early` 1 and two chains. With `set_early(false)` the
    /// same batch stays queued. No value is compared (the triangle's
    /// raster has 2^16 rows).
    fn on_by_default() {
        let one = huge();
        let b = piece_bound(&one);
        assert!(
            b <= PIECE_CAPACITY,
            "the huge triangle's bound {b} is over 2^21"
        );
        let n = (PIECE_CAPACITY / b + 1) as usize;
        let batch = vec![one; n];
        let what = format!("{n} huge triangles of bound {b} at the default capacity");
        let mut off = fresh();
        off.set_early(false);
        off.rasterize_all(&batch).expect("rasterize_all");
        assert_eq!(
            off.queued_fills() as usize,
            n,
            "{what}: set_early(false) made an early flush"
        );
        drop(off);
        let mut r = fresh();
        let ids = r.rasterize_all(&batch).expect("rasterize_all");
        assert_split(&what, &r, &ids[..n - 1], &ids[n - 1..]);
        r.flush();
        let log = r.flush_log();
        assert_eq!(
            (
                log.early,
                log.early_deferred,
                log.chains,
                log.fills as usize
            ),
            (1, 0, 2, n),
            "{what}: {log:?}"
        );
    }
}
