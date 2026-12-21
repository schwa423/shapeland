// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g2-t, the flat chains' bounds on the GPU ("When a bound
//! is wrong", "Reporting", "Test surfaces"), as cases of the GPU harness
//! (`harness`, described in `gpu.rs`): each in a child process under API
//! and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing. `gpu_bounded_loops.rs` is untouched.
//!
//! Step g3, through the hooks, one chain each, every clamp in place
//! (`force_flat_reserve` shrinks the reserve, never a clamp):
//!
//! - `flat_bounds/chains`: the chain unforced (the stage equal to the
//!   model, `RC_KEYS` the pieces of its items, no overflow, guards
//!   intact); then items forced below the total (clamped, bit 1), keys
//!   forced below the pieces (clamped to the reserve, bit 0) and both
//!   (bits 0 and 1), each with the stage equal to the model under the
//!   same reserve, every guard word intact and the keys equal to the
//!   model's `flat_chain_keys` word for word; then the reserve restored.
//!
//! Step g4, through the renderer, the report ("Reporting"), each by the
//! panic's message under `catch_unwind` and `bound_overflows()`:
//!
//! - `flat_bounds/report_flush`: a forced overflow then `flush()` panics,
//!   leaving `bound_overflows()` at 1, keys and items each; the drop
//!   after reports nothing more.
//! - `flat_bounds/report_render`: a forced overflow rendered in place
//!   reports nothing before its command buffer completes, and the first
//!   render after it (a move frame) panics, leaving 1; the drop after
//!   reports nothing more.
//! - `flat_bounds/count_accumulates`: two forced overflows, each
//!   reported by `flush()`, with clean flushes between: the count goes
//!   1, 1, 2, 2.
//! - `flat_bounds/report_drop`: a forced overflow flushed without a wait
//!   is reported when the renderer is dropped.
//! - `flat_bounds/drop_while_panicking`: the same, dropped while the
//!   thread panics: counted, no second panic (which would abort).
//! - `flat_bounds/zero_seeded`, `flat_bounds/zero_corpus`: `bound_overflows()`
//!   0 after `flush()` on the seeded, by-hand and corpus fills.
//!
//! Each test's comment names the mutation it is meant to catch. No kernel
//! is run with a clamp removed or weakened: a clamp is mutated only in
//! the model (`model_flat.rs`). Every kernel mutation named keeps each
//! index in bounds and each loop bounded by CPU-written data (D-21).

mod flat_common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, SMALL, run_in_child};

const MIN: u64 = 60;

/// Seeded fills on the renderer, one `flush()`.
const ZERO: Duration = Duration::from_secs(5 * MIN);
/// 2,331 paths of the corpus.
const CORPUS: Duration = Duration::from_secs(10 * MIN);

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

/// Forced reserves through `run_flat_chains`: clamped, reported in the
/// counts word, every guard word intact, the stage equal to the model.
///
/// Mutations caught (each keeps every index in bounds): `batch_emit`'s
/// thread 0 not writing min(`RC_KEYS`, cap) (`RC_KEYS` the true count);
/// bit 0 or bit 1 not set, or each set as the other; `flat_expand`'s
/// thread 0 writing the total to `RC_ITEMS`; the hook's buffers sized
/// from Σ P and Σ I while the caps take the reserve (the stage differs
/// from the model's under the reserve: `items`' length); the reserve not
/// restored by (u32::MAX, u32::MAX); the keys other than the emission
/// prefix up to the reserve, sorted (`flat_chain_keys`): a key written
/// at a position past the reserve kept in place of an earlier one, or a
/// flat fill's `BatchFill` box other than its corner box.
#[test]
fn forced_reserves_through_the_hooks() {
    run_in_child("flat_bounds/chains", SMALL);
}

/// A forced overflow then `flush()` panics with the report, leaving
/// `bound_overflows()` at 1. The test that fails if nothing reads the
/// words.
///
/// Mutations caught: the overflow words never read (no panic; 0);
/// `flush()` reading them before its wait (the words not yet written);
/// the panic before the count (`bound_overflows()` 0 after it); a word
/// counted once per bit (2 for both).
#[test]
fn report_at_flush() {
    run_in_child("flat_bounds/report_flush", SMALL);
}

/// The report at the first render after the flush's command buffer
/// completes, a move frame; nothing before it, nothing at the drop after
/// it.
///
/// Mutations caught: `poll_flushes` not reading the sets (no panic at
/// the render; the drop reports instead); the words read before their
/// value completed (a report at `render_in_place`, from words not yet
/// written); the offsets not forgotten after the read (the drop reports
/// them again).
#[test]
fn report_at_render() {
    run_in_child("flat_bounds/report_render", SMALL);
}

/// The report at drop, after a flush no one waited for.
///
/// Mutations caught: `MetalRenderer` without `Drop`, or its drop not
/// waiting for the set's last value (no panic).
#[test]
fn report_at_drop() {
    run_in_child("flat_bounds/report_drop", SMALL);
}

/// The drop on a thread already panicking counts and does not panic.
///
/// Mutations caught: the drop panicking while the thread panics (the
/// process aborts: the child exits without its pass marker).
#[test]
fn drop_while_panicking() {
    run_in_child("flat_bounds/drop_while_panicking", SMALL);
}

/// The count is since the renderer's creation: a forced overflow then
/// `flush()` makes it 1, a flush without overflow leaves it 1, another
/// forced overflow then `flush()` makes it 2, a last clean flush leaves
/// it 2.
///
/// Mutations caught: `bound_overflows` reset by a flush (or by a read of
/// the sets that finds nothing); the count set to the latest flush's
/// overflows rather than added to.
#[test]
fn count_accumulates() {
    run_in_child("flat_bounds/count_accumulates", SMALL);
}

/// No overflow on seeded and by-hand fills.
///
/// Mutations caught: P without its 3n term, or I without ⌈9n/8⌉ (a
/// chain clamps and the count is not 0); bit 1 set when the total equals
/// I.
#[test]
fn zero_on_seeded_fills() {
    run_in_child("flat_bounds/zero_seeded", ZERO);
}

/// No overflow on the corpus's fills; skipped when the corpus is absent
/// unless `SPINEXT_REQUIRE_CORPUS=1`.
///
/// Mutations caught: as [`zero_on_seeded_fills`], on the corpus's paths.
#[test]
fn zero_on_the_corpus() {
    run_in_child("flat_bounds/zero_corpus", CORPUS);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::any::Any;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use spinext_core::flat_renderer::FlatRenderer;
    use spinext_core::layout::ITEM_CELLS;
    use spinext_core::{
        Color, FlatPath, Frame, Instance, Placed, RasterId, Rect, Renderer, SurfaceSize, Target,
        TileSize,
    };
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::flat::{
        FlatStageOutput, flat_batch, flat_chain_keys, flat_stage, flat_tables,
    };
    use spinext_metal::model::testing::count_item_pieces;
    use spinext_metal::msl::{RC_FLAT_LEN, RC_FLAT_TOTAL, RC_ITEMS, RC_KEYS, RC_OVERFLOW};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};

    use super::flat_common::{
        FlatCase, NO_RESERVE, UNIT, assert_stage_eq, by_hand_cases, corpus_cases, flat_of, pairs,
        seeded_cases, word,
    };
    use super::harness::{NO_DEVICE, PASSED};

    /// The report's message ("Reporting").
    const REPORT: &str = "internal error: a flat chain exceeded its piece or item bound";

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| match case {
            "flat_bounds/chains" => chains(),
            "flat_bounds/report_flush" => report_flush(),
            "flat_bounds/report_render" => report_render(),
            "flat_bounds/report_drop" => report_drop(),
            "flat_bounds/count_accumulates" => count_accumulates(),
            "flat_bounds/drop_while_panicking" => drop_while_panicking(),
            "flat_bounds/zero_seeded" => zero_seeded(),
            "flat_bounds/zero_corpus" => zero_corpus(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer() -> MetalRenderer {
        <MetalRenderer as Hooks>::with_stages(Stages::All).expect("a Metal device")
    }

    /// The text of a caught panic.
    fn message(e: &(dyn Any + Send)) -> String {
        if let Some(s) = e.downcast_ref::<String>() {
            s.clone()
        } else if let Some(s) = e.downcast_ref::<&str>() {
            (*s).to_owned()
        } else {
            String::new()
        }
    }

    /// Asserts that `result` is the report's panic.
    fn assert_report(what: &str, result: Result<(), Box<dyn Any + Send>>) {
        match result {
            Ok(()) => panic!("{what}: no report"),
            Err(e) => {
                let m = message(&*e);
                assert!(m.contains(REPORT), "{what}: panicked with {m:?}");
            }
        }
    }

    /// Drops `r`, whose overflow words were read, and asserts that the
    /// drop reports nothing.
    fn assert_drop_quiet(what: &str, r: MetalRenderer) {
        let dropped = catch_unwind(AssertUnwindSafe(move || drop(r)));
        if let Err(e) = dropped {
            panic!(
                "{what}: the drop reported words already read: {}",
                message(&*e)
            );
        }
    }

    /// The by-hand shapes but the 2^20 ones, and a few seeded fills: one
    /// chain of some hundreds of items.
    fn chain_fills() -> Vec<FlatCase> {
        let mut out: Vec<FlatCase> = by_hand_cases()
            .into_iter()
            .filter(|c| !c.name.contains("2^20"))
            .collect();
        out.extend(seeded_cases(0x017_3101, 8).into_iter().take(24));
        out
    }

    /// The pieces the first `k` items of the stage's only chain emit.
    fn pieces_of_items(stage: &FlatStageOutput, k: usize) -> u32 {
        let chain = &stage.tables.chains[0];
        stage.items[chain.item_base as usize..]
            .iter()
            .take(k)
            .map(|i| {
                let s = &stage.segments[(chain.segment_base + i.segment) as usize];
                count_item_pieces(s, i.first, ITEM_CELLS)
            })
            .sum()
    }

    /// The model's keys of the only chain of `out` (`n` fills):
    /// `flat_chain_keys` of `flat_batch`, up to the chain's reserve.
    fn chain_keys(fills: &[(&FlatPath, Placed)], n: usize, out: &FlatStageOutput) -> Vec<u64> {
        let b = flat_batch(fills, &[n], out, 0);
        flat_chain_keys(&b, out.tables.chains[0].piece_bound)
    }

    fn chains() {
        let mut r = renderer();
        let cases = chain_fills();
        let fills = pairs(&cases);
        let n = cases.len();
        let free = r.run_flat_chains(&fills, &[n]);
        let model = flat_stage(flat_tables(&fills, &[n], NO_RESERVE));
        assert_stage_eq("unforced", &free.stage, &model);
        assert!(free.guards_intact, "unforced: a guard word changed");
        assert_eq!((free.rc.len(), free.keys.len()), (1, 1), "one chain");
        let total = word(&model.rc[0][..], RC_FLAT_TOTAL) as usize;
        assert!(total > 6, "the chain's items: {total}");
        let pieces = pieces_of_items(&model, total);
        let rc = &free.rc[0][..];
        assert_eq!(word(rc, RC_KEYS), pieces, "unforced: RC_KEYS");
        let want_keys = chain_keys(&fills, n, &model);
        assert!(
            free.keys[0] == want_keys,
            "unforced: keys differ from flat_chain_keys"
        );
        assert_eq!(
            want_keys.len(),
            pieces as usize,
            "unforced: the model's keys"
        );
        assert_eq!(word(rc, RC_OVERFLOW), 0, "unforced: RC_OVERFLOW");
        for w in [RC_FLAT_LEN, RC_FLAT_TOTAL, RC_ITEMS] {
            assert_eq!(word(rc, w), word(&model.rc[0][..], w), "unforced: word {w}");
        }
        let three = pieces_of_items(&model, 3);
        assert!(three >= 2, "the first three items' pieces: {three}");
        for (what, reserve, bits) in [
            ("items forced to 3", [u32::MAX, 3], 2),
            ("keys forced to half", [pieces / 2, u32::MAX], 1),
            ("both", [three / 2, 3], 3),
        ] {
            r.force_flat_reserve(reserve[0], reserve[1]);
            let got = r.run_flat_chains(&fills, &[n]);
            let want = flat_stage(flat_tables(&fills, &[n], reserve));
            assert_stage_eq(what, &got.stage, &want);
            assert!(got.guards_intact, "{what}: a guard word changed");
            let rc = &got.rc[0][..];
            let kept_items = total.min(reserve[1] as usize);
            assert_eq!(word(rc, RC_ITEMS), kept_items as u32, "{what}: RC_ITEMS");
            let emitted = pieces_of_items(&want, kept_items);
            let keys = emitted.min(reserve[0]);
            assert_eq!(word(rc, RC_KEYS), keys, "{what}: RC_KEYS");
            assert_eq!(word(rc, RC_OVERFLOW), bits, "{what}: RC_OVERFLOW");
            let want_keys = chain_keys(&fills, n, &want);
            assert_eq!(want_keys.len(), keys as usize, "{what}: the model's keys");
            assert!(
                got.keys[0] == want_keys,
                "{what}: keys differ from flat_chain_keys"
            );
        }
        r.force_flat_reserve(u32::MAX, u32::MAX);
        let again = r.run_flat_chains(&fills, &[n]);
        assert!(again == free, "the reserve restored: differs");
    }

    /// A fill of many pieces: a polygon of 256 points on a circle of 3,000
    /// subpixels.
    fn many_pieces() -> spinext_core::FlatPath {
        let points = (0..256)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 256.0;
                [
                    (3000.0 * a.cos()).round() as i32,
                    (3000.0 * a.sin()).round() as i32,
                ]
            })
            .collect();
        flat_of(points, vec![256])
    }

    /// A renderer with the reserve forced to `reserve` and the fill of
    /// [`many_pieces`] queued; the fill's raster.
    fn forced(reserve: [u32; 2]) -> (MetalRenderer, RasterId) {
        let mut r = renderer();
        r.force_flat_reserve(reserve[0], reserve[1]);
        let f = r.upload_flat(&many_pieces()).expect("valid");
        let id = r.rasterize_placed(f, &place_at(1000)).expect("valid");
        (r, id)
    }

    /// [`UNIT`] moved by `d` subpixels on each axis.
    fn place_at(d: i64) -> Placed {
        Placed {
            a: UNIT.a,
            c: [d << 39, d << 39],
        }
    }

    fn report_flush() {
        for (what, reserve) in [("keys", [16, u32::MAX]), ("items", [u32::MAX, 1])] {
            let (mut r, _) = forced(reserve);
            assert_eq!(r.bound_overflows(), 0, "{what}: before the flush");
            let got = catch_unwind(AssertUnwindSafe(|| r.flush()));
            assert_report(what, got);
            assert_eq!(r.bound_overflows(), 1, "{what}: after the flush");
            assert_drop_quiet(what, r);
        }
    }

    /// A frame of 200 × 200 with the raster `id` at (`dx`, 100).
    fn frame(id: RasterId, dx: i32) -> Frame {
        let size = SurfaceSize::new(200, 200);
        let mut frame = Frame::new(size, Color::new(0, 0, 0, 255));
        frame.damage = vec![Rect::of_surface(size)];
        frame.instances.push(Instance {
            raster: id,
            dx,
            dy: 100,
            color: Color::new(200, 100, 50, 255),
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 0,
        });
        frame
    }

    fn report_render() {
        let (mut r, id) = forced([16, u32::MAX]);
        let size = SurfaceSize::new(200, 200);
        let token = r
            .render_in_place(&frame(id, 100), TileSize::T16, &[Rect::of_surface(size)])
            .expect("renders");
        assert_eq!(r.bound_overflows(), 0, "before completion");
        token.wait();
        assert_eq!(r.bound_overflows(), 0, "before any read point");
        let mut target = Target::new(size);
        let got = catch_unwind(AssertUnwindSafe(|| {
            r.render(&frame(id, 104), TileSize::T16, &mut target)
                .expect("renders");
        }));
        assert_report("the first move frame after completion", got);
        assert_eq!(r.bound_overflows(), 1, "after the move frame");
        assert_drop_quiet("after the move frame", r);
    }

    fn count_accumulates() {
        let (mut r, _) = forced([16, u32::MAX]);
        let got = catch_unwind(AssertUnwindSafe(|| r.flush()));
        assert_report("the first overflow", got);
        assert_eq!(r.bound_overflows(), 1, "after the first overflow");
        let clean = |r: &mut MetalRenderer, what: &str, want: u64| {
            r.force_flat_reserve(u32::MAX, u32::MAX);
            let f = r.upload_flat(&many_pieces()).expect("valid");
            r.rasterize_placed(f, &place_at(1000)).expect("valid");
            r.flush();
            assert_eq!(r.bound_overflows(), want, "{what}");
        };
        clean(&mut r, "a clean flush after one overflow", 1);
        r.force_flat_reserve(u32::MAX, 1);
        let f = r.upload_flat(&many_pieces()).expect("valid");
        r.rasterize_placed(f, &place_at(1000)).expect("valid");
        let got = catch_unwind(AssertUnwindSafe(|| r.flush()));
        assert_report("the second overflow", got);
        assert_eq!(r.bound_overflows(), 2, "after the second overflow");
        clean(&mut r, "a clean flush after two overflows", 2);
        assert_drop_quiet("after two overflows", r);
    }

    fn report_drop() {
        let (mut r, _) = forced([16, u32::MAX]);
        r.flush_no_wait();
        let got = catch_unwind(AssertUnwindSafe(move || drop(r)));
        assert_report("the drop", got);
    }

    fn drop_while_panicking() {
        let (mut r, _) = forced([u32::MAX, 1]);
        r.flush_no_wait();
        let got = catch_unwind(AssertUnwindSafe(move || {
            let _held = r;
            panic!("an outer panic");
        }));
        match got {
            Ok(()) => panic!("the outer panic was lost"),
            Err(e) => assert_eq!(message(&*e), "an outer panic"),
        }
    }

    /// Rasterizes `cases` in batches of 500 through
    /// `rasterize_placed_all`, flushes, and asserts no overflow.
    fn zero_after_flush(what: &str, cases: &[FlatCase]) {
        let mut r = renderer();
        for batch in cases.chunks(500) {
            let pairs: Vec<_> = batch
                .iter()
                .map(|c| (r.upload_flat(&c.flat).expect("valid"), c.placed))
                .collect();
            r.rasterize_placed_all(&pairs).expect("valid");
        }
        r.flush();
        assert_eq!(r.bound_overflows(), 0, "{what}: bound_overflows");
        assert!(r.flush_log().flat_chains >= 1, "{what}: no flat chain");
    }

    fn zero_seeded() {
        let mut cases = by_hand_cases();
        for seed in [0x017_3102u64, 0x017_3103, 0x017_3104] {
            cases.extend(seeded_cases(seed, 60));
        }
        zero_after_flush("seeded", &cases);
    }

    fn zero_corpus() {
        let Some(cases) = corpus_cases() else {
            return;
        };
        assert!(cases.len() > 1000, "only {} corpus fills", cases.len());
        zero_after_flush("corpus", &cases);
    }
}
