// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Steps g2 and g3 of design/030: a failed command buffer in the renderer
//! and the recovery from it (section 5's checks 1 to 3), as cases of the
//! GPU harness (`harness`, described in `gpu.rs`): each in a child process
//! under API and shader validation, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set.
//!
//! Every failure is made by the hook `Hooks::fail_commit(n)`: the n-th
//! command buffer committed from then runs as any other and is reported
//! ended in error once it has finished. No kernel is made to fail, hang
//! or run long.
//!
//! - The sweeps (`sweep_*`): a script of calls is run once for each
//!   command buffer it commits, that one failed, so that a failure in
//!   every kind of command buffer is met by whichever call comes to it.
//!   The failed values are then 1, 2, 3 and so on to the last, and those
//!   without a value are counted. Each run ends in [`cases::World::end`]:
//!   what every token and every call does once the failure is latched.
//! - `met_by_*`: section 5's list of where a failure is met. A wait needs
//!   work that runs meanwhile: a long frame, large and of many
//!   rectangles; such a case is repeated and counts how often the wait
//!   met the failure.
//! - `wrappers_panic`, `drops_*`, `good_frames`, `reported_once_finished`.
//! - `recovered_*`: the same cases, whose renderers are not dropped at the
//!   failure but recovered, with the hook `Hooks::lose_at_recovery` that
//!   overwrites what a recovery drops. A sweep then runs its script again
//!   on the same renderer with a second and a third failure, one of them
//!   in the first command buffer after a recovery, and at last to its end;
//!   any other case draws [`cases::afterwards`]. Every pixel and raster
//!   value is `cpu`'s, as a new renderer's are, every id and token from
//!   before is refused, and no id is given twice
//!   ([`cases::World::recover`]).
//! - The rest: what else section 3 says of a recovery. Its limit of 2
//!   seconds is tested on the model (`timeline_failure.rs`, `the_limit`).

mod flat_common;
mod harness;
mod image_cases;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// The kernels are compiled once for each run of a script.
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

macro_rules! cases {
    ($($(#[$doc:meta])* $name:ident;)*) => {
        $($(#[$doc])*
        #[test]
        fn $name() {
            run_in_child(concat!("failure/", stringify!($name)), TIMEOUT);
        })*
    };
}

cases! {
    /// Renders waited for and in place, flushes joined to them and apart,
    /// `raster_value` of a queued fill and of a held one.
    ///
    /// Mutations: `copy_damaged` before the wait's error is passed up; the
    /// failed value counted completed; a call without its check of the
    /// latch; a token that waits or reads while failed.
    sweep_plain;
    /// Early flushes by capacity (T1) and at a batch's end (T2), one of
    /// them carrying a compaction.
    ///
    /// Mutation: the early flush's guard answering a failed poll with a
    /// deferral, or panicking.
    sweep_early;
    /// Compactions carried by a render, by a flush apart and alone.
    sweep_compaction;
    /// Growth from a pool of one entry, in a render's command buffer and a
    /// flush's.
    sweep_growth;
    /// A fill over the forced piece capacity: its command buffer, the last
    /// of its chunks', has a value.
    sweep_chunked;
    /// A fill of more pieces than one merge holds: its first command
    /// buffer, with the pool's growth, has no value and is waited for
    /// within the call.
    ///
    /// Mutations: the hook or the latch without the command buffers that
    /// have no value; the merged count read after a failed wait.
    sweep_chunked_inner;
    /// An upload to an image, the image pool's growth, a frame that
    /// paints, a render into an image, a pass of the caller's own.
    sweep_images;
    /// Flat paths rasterized one at a time and in batches, flushed early
    /// and by a render.
    sweep_flat;
    /// Rasterized, placed and sorted on the model: the pool's growth from
    /// the CPU and every band but the last have command buffers of their
    /// own without a value.
    ///
    /// Mutations: `add_on_cpu` writing the pool after a failed growth; a
    /// band's wait not latching.
    sweep_from_composite;
    /// The same with the sort on the GPU.
    sweep_from_sort;
    /// Rasterized on the model, the rest on the GPU: growth only.
    sweep_from_place;

    /// A waited render's own command buffer fails, with the error word set
    /// too: an error, not the error word's panic.
    ///
    /// Mutation: the error word read before the wait's error is passed up.
    met_by_a_render;
    /// Both frame slots busy: the reclaim's wait meets it.
    met_by_a_frame_slot;
    /// Both staging sets busy: a flush's wait for the older meets it.
    met_by_a_staging_set;
    /// The settling before a compaction: nothing is compacted.
    met_by_a_settling;
    /// `raster_value`'s wait: no byte of the pool is read.
    met_by_raster_value;
    /// The early flush's guard in `rasterize_all` polls and never waits.
    met_by_the_early_guard;
    /// A release is the first to see it: `Ok`, no wait, nothing read.
    ///
    /// Mutation: `release` passing the poll's failure up, or learning the
    /// pool after it.
    met_by_a_release;
    /// Each token's calls and `completed()` are the first to see it.
    met_by_a_token;
    /// A token that was complete, into whose target a lost render was
    /// issued since.
    a_later_writer_lost;
    /// A failure latched through a token while a pass of the caller's is
    /// open: the pass commits, its value is lost, its commit polls nothing.
    an_open_pass;

    /// Every call that has a `try_` twin panics, with the failure's text,
    /// when it is the first to see the failure.
    wrappers_panic;

    /// A renderer dropped with a failure not yet seen, latched, and on a
    /// thread already panicking: at once, no panic, and its tokens say so
    /// after it.
    drops_after_a_failure;
    /// A renderer dropped with flat rows unread, in a child process (its
    /// fault is an abort): the rows, which hold an overflow, are not read.
    /// The same drop without the failure reports the overflow.
    ///
    /// Mutations: a drop that panics at the failed wait, or reads the rows
    /// after it.
    drops_with_flat_rows_unread;

    /// With the hook armed for a command buffer never reached, and taken
    /// back, every count is that of a renderer it was never used on; the
    /// new queries count nothing.
    ///
    /// Mutations: a wait or a read for the latch; `fail_commit(0)` that
    /// leaves the request.
    good_frames;
    /// The hook reports the command buffer once it has finished, not
    /// while it runs.
    reported_once_finished;

    /// Mutations, of this and every `recovered_*` case: a recovery that
    /// keeps the queue, the open group, the rasters' ids or bounds, the
    /// pool's state, slots, pending releases or due compaction, the
    /// target, the unread error words; that gives an id again; that leaves
    /// a value lost not recorded.
    recovered_sweep_plain;
    /// Mutation: the open group kept.
    recovered_sweep_early;
    /// Mutation: the pool's holes or its due compaction kept.
    recovered_sweep_compaction;
    recovered_sweep_growth;
    recovered_sweep_chunked;
    recovered_sweep_chunked_inner;
    /// Mutations: the image pool's ranges, uploads or growth copy kept; a
    /// new image not zeroed.
    recovered_sweep_images;
    /// Mutations: the flat queue, the arena's records or the unread flat
    /// rows kept.
    recovered_sweep_flat;
    recovered_sweep_from_composite;
    recovered_sweep_from_sort;
    recovered_sweep_from_place;
    recovered_met_by_a_render;
    recovered_met_by_a_frame_slot;
    recovered_met_by_a_staging_set;
    recovered_met_by_a_settling;
    recovered_met_by_raster_value;
    recovered_met_by_the_early_guard;
    recovered_met_by_a_release;
    recovered_met_by_a_token;
    recovered_a_later_writer_lost;
    recovered_an_open_pass;
    recovered_wrappers_panic;

    /// `recover()` with nothing latched changes nothing, on a new
    /// renderer, with work in flight, and with a failed command buffer
    /// that no call has seen.
    ///
    /// Mutation: a recovery that releases with nothing latched.
    nothing_latched;
    /// A token whose render completed before the failure, and whose target
    /// no lost render writes, waits and gives its pixels after the
    /// recovery, twice; one whose error word is unread does not read it.
    ///
    /// Mutations: the target kept; a frame slot's generation not moved on;
    /// every token of an earlier value refused.
    a_surviving_token;
    /// A token complete before the failure whose target a lost band or a
    /// lost render wrote is refused for good, though its own render is
    /// complete; so is one of a render without damage.
    ///
    /// Mutation: a failed band not recorded with the target's writers.
    an_older_token_of_a_lost_target;
    /// The caller's `Target` is untouched by the failure and by the
    /// recovery. A caller that forgets full damage keeps its own pixels
    /// outside the damage, and gets zeros there from a render in place.
    ///
    /// Mutation: the target kept.
    the_callers_target;
    /// Each count of a recovered renderer's calls is a new one's, but for
    /// the buffers it still has, whatever the failure left half way: a
    /// flush not waited for, a compaction due, fills queued.
    ///
    /// Mutation: a queue kept.
    counters_after_a_recovery;
    /// What decides when to flush early, to compact and to grow starts
    /// again.
    ///
    /// Mutations: the open chain, the pool's holes, its live size or its
    /// ends, the due compaction or a flush's value kept.
    decisions_after_a_recovery;
    /// The timing probe goes on: what completed before the failure can
    /// still be taken, and after it every render and flush is recorded.
    ///
    /// Mutation: the open entries kept.
    the_probe_after_a_recovery;
    /// The two texts of the wrappers' panics, by whether a poll or a wait
    /// met the failure, and a lost token's after the recovery.
    ///
    /// Mutation: the recovery leaving which of them met the last.
    panic_texts;
    /// Memory that is used again holds a pattern: fills without a piece or
    /// with empty rows, the pool read back against a new renderer's,
    /// images never written, written in part, and grown after a growth
    /// whose copy never ran.
    ///
    /// Mutations: a new image not zeroed; the growth copy kept.
    dirty_memory;
    /// Work still running at the recovery is waited for.
    behind_a_long_frame;
    /// A drop after a recovery reads no flat row of before it, and still
    /// reports one of after it.
    ///
    /// Mutation: the unread flat rows kept.
    drops_after_a_recovery;

    /// A renderer dropped with a prepared chain's or a chunked fill's
    /// overflow words unread, which hold an overflow: a drop that meets a
    /// failure, or comes after one, does not read them; without a failure
    /// it reports them.
    ///
    /// Mutations: a drop that panics at the failed poll or wait, or reads
    /// the words after it; one that does not wait for a chunked fill.
    drops_with_overflow_words_unread;
    /// The same words unread at a recovery: neither a drop nor a later
    /// flush reads or waits for them, though their lost value is then at
    /// most `completed()`, and an overflow after it is reported as ever.
    ///
    /// Mutations: the chunked fills' counts or the prepared chains' words
    /// kept by the recovery.
    overflow_words_at_a_recovery;
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeSet;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use objc2::rc::autoreleasepool;
    use spinext_core::flat::{CheckedFlat, CheckedPlaced};
    use spinext_core::flat_renderer::{FlatId, FlatRenderer};
    use spinext_core::{
        Color, Error, FillRule, FlatPath, Frame, ImageDesc, ImageId, ImageKind, Intermediates,
        Placed, PreparedFill, RasterId, Rect, Renderer, Segment, SurfaceSize, Target, TexelRect,
        TileSize, TimelineValue,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::images::ImageRender;
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, Tally, tally};
    use spinext_metal::renderer::testing::{
        FlushLog, FrameLog, Hooks, ImageHooks, ImageLog, PoolLog, Stages,
    };
    use spinext_metal::renderer::{InPlace, MetalRenderer};
    use spinext_testkit::compare::compare_exact;

    use super::flat_common::{K, UNIT, flat_of};
    use super::harness::{NO_DEVICE, PASSED};
    use super::image_cases::{cover_fill, desc, plain_paint, whole};
    use super::stage_check::{fill, instance, rect, triangle};

    const SIZE: SurfaceSize = SurfaceSize {
        width: 128,
        height: 96,
    };
    const TILE: TileSize = TileSize::T16;
    const BACKGROUND: Color = Color::WHITE;

    /// The repetitions of a case that needs work running meanwhile.
    const REPS: usize = 6;

    /// The most command buffers a script commits.
    const MOST: u64 = 64;

    /// In the text of each panicking wrapper.
    const WAIT_TEXT: &str = "command buffer did not complete";

    /// In the text of the hook's failure.
    const HOOK_TEXT: &str = "test hook";

    /// The whole text of a wrapper's panic, before the failure's, where a
    /// wait met it and where a poll did, and for work lost before a
    /// recovery.
    const WAIT_MET: &str = "internal error: a render's command buffer did not complete: ";
    const POLL_MET: &str =
        "internal error: a flush's or a joined render's command buffer did not complete: ";
    const LOST_TEXT: &str =
        "internal error: a render's command buffer did not complete: lost to an earlier failure";

    /// Whether the case is a `recovered_*` one: [`World::end`] and
    /// [`sweep`] go on with a recovery.
    static RECOVER: AtomicBool = AtomicBool::new(false);

    fn recovers() -> bool {
        RECOVER.load(Ordering::Relaxed)
    }

    /// In the text of a flat overflow's report.
    const OVERFLOW_TEXT: &str = "a flat chain exceeded its piece or item bound";

    /// In the text of a prepared or a chunked fill's.
    const PIECE_OVERFLOW_TEXT: &str = "a fill's pieces exceeded their bound";

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case.strip_prefix("failure/").unwrap_or(case);
        let recovered = name.strip_prefix("recovered_");
        RECOVER.store(recovered.is_some(), Ordering::Relaxed);
        let name = recovered.unwrap_or(name);
        autoreleasepool(|_| match name {
            "sweep_plain" => sweep(name, || fresh(Stages::All), plain, false),
            "sweep_early" => sweep(name, early_world, early, false),
            "sweep_compaction" => sweep(name, || fresh(Stages::All), compaction, false),
            "sweep_growth" => sweep(name, || small_pool(Stages::All), growth, false),
            "sweep_chunked" => sweep(name, chunked_world, chunked, false),
            "sweep_chunked_inner" => {
                sweep(name, || small_pool(Stages::All), chunked_inner, true);
            }
            "sweep_images" => sweep(name, image_world, images, false),
            "sweep_flat" => sweep(name, flat_world, flat, false),
            "sweep_from_composite" => {
                sweep(name, || banded_world(Stages::Composite), below_all, true);
            }
            "sweep_from_sort" => sweep(name, || banded_world(Stages::Sort), below_all, true),
            "sweep_from_place" => sweep(name, || banded_world(Stages::Place), below_all, true),
            "met_by_a_render" => met_by_a_render(),
            "met_by_a_frame_slot" => met_by_a_frame_slot(),
            "met_by_a_staging_set" => met_by_a_staging_set(),
            "met_by_a_settling" => met_by_a_settling(),
            "met_by_raster_value" => met_by_raster_value(),
            "met_by_the_early_guard" => met_by_the_early_guard(),
            "met_by_a_release" => met_by_a_release(),
            "met_by_a_token" => met_by_a_token(),
            "a_later_writer_lost" => a_later_writer_lost(),
            "an_open_pass" => an_open_pass(),
            "wrappers_panic" => wrappers_panic(),
            "drops_after_a_failure" => drops_after_a_failure(),
            "drops_with_flat_rows_unread" => drops_with_flat_rows_unread(),
            "good_frames" => good_frames(),
            "reported_once_finished" => reported_once_finished(),
            "nothing_latched" => nothing_latched(),
            "a_surviving_token" => a_surviving_token(),
            "an_older_token_of_a_lost_target" => an_older_token_of_a_lost_target(),
            "the_callers_target" => the_callers_target(),
            "counters_after_a_recovery" => counters_after_a_recovery(),
            "decisions_after_a_recovery" => decisions_after_a_recovery(),
            "the_probe_after_a_recovery" => the_probe_after_a_recovery(),
            "panic_texts" => panic_texts(),
            "dirty_memory" => dirty_memory(),
            "behind_a_long_frame" => behind_a_long_frame(),
            "drops_after_a_recovery" => drops_after_a_recovery(),
            "drops_with_overflow_words_unread" => drops_with_overflow_words_unread(),
            "overflow_words_at_a_recovery" => overflow_words_at_a_recovery(),
            _ => panic!("unknown case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    // ------------------------------------------------------ helpers

    fn tv(v: u64) -> TimelineValue {
        TimelineValue::new(v)
    }

    fn fresh(stages: Stages) -> MetalRenderer {
        <MetalRenderer as Hooks>::with_stages(stages).expect("a Metal device")
    }

    /// The panic's text; the call must panic.
    fn panic_text(what: &str, call: impl FnOnce()) -> String {
        let payload = match catch_unwind(AssertUnwindSafe(call)) {
            Ok(()) => panic!("{what}: no panic"),
            Err(payload) => payload,
        };
        match payload.downcast::<String>() {
            Ok(text) => *text,
            Err(payload) => (*payload.downcast::<&str>().expect("a panic with a text")).to_owned(),
        }
    }

    /// Asserts that `call` panics as a wrapper of a failed command buffer.
    fn assert_wrapper(what: &str, call: impl FnOnce()) {
        let text = panic_text(what, call);
        assert!(
            text.contains(WAIT_TEXT) && text.contains(HOOK_TEXT),
            "{what}: panicked with {text:?}"
        );
    }

    /// `n` rectangles of 8 × 8 pixels, 16 pieces each at most.
    fn squares(n: usize) -> Vec<PreparedFill> {
        (0..n as i32)
            .map(|k| fill(rect(k % 3, 0, 8 + k % 3, 8), FillRule::NonZero))
            .collect()
    }

    /// `n` rectangles of 6 × 80 pixels.
    fn tall(n: usize) -> Vec<PreparedFill> {
        (0..n as i32)
            .map(|k| fill(rect(k % 3, 0, 6 + k % 3, 80), FillRule::NonZero))
            .collect()
    }

    /// A target's bytes unlike any a render writes over the whole surface.
    fn pattern(size: SurfaceSize) -> Vec<u8> {
        (0..size.width * size.height)
            .flat_map(|k| [(k % 251) as u8, (k / 251 % 241) as u8, 17, 255])
            .collect()
    }

    /// Polls with `completed()` until a failure is latched.
    fn until_latched(what: &str, r: &MetalRenderer) {
        let start = Instant::now();
        while r.failure().is_none() {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "{what}: nothing latched"
            );
            std::thread::sleep(Duration::from_millis(1));
            let _ = r.completed();
        }
    }

    /// Long enough for a small command buffer to end unseen; a case that
    /// relies on it is repeated.
    fn let_it_end() {
        std::thread::sleep(Duration::from_millis(300));
    }

    struct Image {
        metal: ImageId,
        cpu: ImageId,
        desc: ImageDesc,
    }

    /// A renderer beside `cpu`, given the same calls until the first
    /// failure.
    pub struct World {
        what: String,
        r: MetalRenderer,
        cpu: CpuRenderer,
        /// Each raster's id in both; `None` once released.
        held: Vec<Option<(RasterId, RasterId)>>,
        flats: Vec<(FlatId, FlatId)>,
        images: Vec<Image>,
        tokens: Vec<InPlace>,
        renders: Vec<ImageRender>,
        /// The rectangle of the long frame.
        long: Option<usize>,
        /// The call that met the failure, and what it counted.
        met: Option<(String, Tally)>,
        /// Whether a recovery overwrites what it drops.
        lose: bool,
        /// Whether the renderer has recovered.
        again: bool,
        /// The counts that go on through a recovery, as they were at the
        /// last.
        base: (PoolLog, ImageLog),
        /// Every id given out, none twice.
        rasters_seen: BTreeSet<RasterId>,
        flats_seen: BTreeSet<FlatId>,
        images_seen: BTreeSet<ImageId>,
        /// The ids given out, the tokens (with whether each was complete)
        /// and the lost values, first and last, from before the last
        /// recovery.
        old_rasters: Vec<RasterId>,
        old_flats: Vec<FlatId>,
        old_images: Vec<ImageId>,
        old_tokens: Vec<(InPlace, bool)>,
        old_renders: Vec<(ImageRender, bool)>,
        lost: Vec<(TimelineValue, TimelineValue)>,
    }

    impl World {
        fn new(what: &str, r: MetalRenderer) -> Self {
            Self {
                what: what.to_owned(),
                r,
                cpu: CpuRenderer::new(),
                held: Vec::new(),
                flats: Vec::new(),
                images: Vec::new(),
                tokens: Vec::new(),
                renders: Vec::new(),
                long: None,
                met: None,
                lose: true,
                again: false,
                base: Default::default(),
                rasters_seen: BTreeSet::new(),
                flats_seen: BTreeSet::new(),
                images_seen: BTreeSet::new(),
                old_rasters: Vec::new(),
                old_flats: Vec::new(),
                old_images: Vec::new(),
                old_tokens: Vec::new(),
                old_renders: Vec::new(),
                lost: Vec::new(),
            }
        }

        /// Compactions since the last recovery.
        fn compactions(&self) -> u32 {
            self.r.pool_log().compactions - self.base.0.compactions
        }

        /// Growths of the raster pool since the last recovery.
        fn grows(&self) -> u32 {
            self.r.pool_log().grows - self.base.0.grows
        }

        /// Records a raster of both, whose id is new; its index.
        fn hold(&mut self, metal: RasterId, cpu: RasterId) -> usize {
            let new = self.rasters_seen.insert(metal);
            assert!(new, "{}: {metal:?} given twice", self.what);
            self.held.push(Some((metal, cpu)));
            self.held.len() - 1
        }

        fn hold_flat(&mut self, metal: FlatId, cpu: FlatId) -> usize {
            let new = self.flats_seen.insert(metal);
            assert!(new, "{}: {metal:?} given twice", self.what);
            self.flats.push((metal, cpu));
            self.flats.len() - 1
        }

        /// Makes a call that fails exactly when it leaves a failure
        /// latched.
        fn call<T>(
            &mut self,
            name: &str,
            f: impl FnOnce(&mut MetalRenderer) -> Result<T, Error>,
        ) -> Result<T, Error> {
            let what = format!("{}: {name}", self.what);
            assert_eq!(self.r.failure(), None, "{what}: before it");
            let start = tally();
            let got = f(&mut self.r);
            let counted = tally().since(start);
            match (&got, self.r.failure()) {
                (Ok(_), None) => {}
                (Err(Error::GpuFailed), Some(_)) => self.met = Some((name.to_owned(), counted)),
                (Err(e), latched) => panic!("{what}: {e}, with {latched:?} latched"),
                (Ok(_), Some(f)) => panic!("{what}: Ok, having seen {f:?}"),
            }
            got
        }

        /// Whether the call `name` met the failure, in or after a wait it
        /// made.
        fn met_waiting(&self, name: &str) -> bool {
            let (met, counted) = self.met.as_ref().expect("a failure met");
            met == name && counted.waits > 0
        }

        /// `rasterize_all`; the index of the first.
        fn add(&mut self, fills: &[PreparedFill]) -> Result<usize, Error> {
            let first = self.held.len();
            let ids = self.call("rasterize_all", |r| r.rasterize_all(fills))?;
            assert_eq!(ids.len(), fills.len());
            let cpu = self.cpu.rasterize_all(fills).expect("cpu");
            for (id, cpu) in ids.into_iter().zip(cpu) {
                self.hold(id, cpu);
            }
            Ok(first)
        }

        fn add_one(&mut self, fill: &PreparedFill) -> Result<usize, Error> {
            let id = self.call("rasterize", |r| r.rasterize(fill))?;
            let cpu = self.cpu.rasterize(fill).expect("cpu");
            Ok(self.hold(id, cpu))
        }

        /// Releases rasters: always `Ok`, without a wait. An error here
        /// says that a release was the first to see the failure.
        fn release(&mut self, which: impl IntoIterator<Item = usize>) -> Result<(), Error> {
            for k in which {
                let (metal, cpu) = self.held[k].take().expect("a held raster");
                let start = tally();
                assert_eq!(self.r.release(metal), Ok(()), "{}: release", self.what);
                let counted = tally().since(start);
                assert_eq!(counted.waits, 0, "{}: a release waited", self.what);
                self.cpu.release(cpu).expect("cpu");
                if self.r.failure().is_some() {
                    assert_eq!(counted.bytes_read, 0, "{}: read at a failure", self.what);
                    self.met = Some(("release".to_owned(), counted));
                    return Err(Error::GpuFailed);
                }
            }
            Ok(())
        }

        fn flush(&mut self) -> Result<(), Error> {
            self.call("flush", |r| r.try_flush())
        }

        /// The queue flushed in a command buffer of its own, not waited
        /// for: a render without a damaged tile.
        fn flush_unwaited(&mut self) -> Result<(), Error> {
            let f = Frame::new(SIZE, BACKGROUND);
            self.call("render, no damage", |r| {
                r.render_in_place(&f, TILE, &[]).map(drop)
            })
        }

        fn value(&mut self, k: usize) -> Result<(), Error> {
            let (metal, cpu) = self.held[k].expect("a held raster");
            let got = self.call("raster_value", |r| r.raster_value(metal))?;
            let want = self.cpu.raster_value(cpu).expect("cpu");
            assert!(got == want, "{}: raster {k}'s value", self.what);
            Ok(())
        }

        /// The rasters held, by index.
        fn all(&self) -> Vec<usize> {
            (0..self.held.len())
                .filter(|&k| self.held[k].is_some())
                .collect()
        }

        /// The same frame for both: `paint`'s image under raster `cover`
        /// if given, then the rasters `of` in rows of ten.
        fn frames(
            &self,
            size: SurfaceSize,
            of: &[usize],
            paint: Option<(usize, usize)>,
        ) -> [Frame; 2] {
            [true, false].map(|metal| {
                let id = |k: usize| {
                    let (m, c) = self.held[k].expect("a held raster");
                    if metal { m } else { c }
                };
                let mut f = Frame::new(size, BACKGROUND);
                if let Some((cover, image)) = paint {
                    let i = &self.images[image];
                    let image = if metal { i.metal } else { i.cpu };
                    f.instances.push(whole(id(cover), Color::WHITE, 255));
                    f.paints.push(plain_paint(image, i.desc, true));
                }
                for (n, &k) in of.iter().enumerate() {
                    let n = n as i32;
                    let color = Color::new(200, (5 * n % 200) as u8, 40, 255);
                    f.instances
                        .push(instance(id(k), n % 10 * 12, n / 10 * 12, color, 0));
                }
                f.damage = vec![Rect::of_surface(size)];
                f
            })
        }

        /// A waited render of the whole surface: `cpu`'s pixels, or an
        /// error and the target as it was.
        fn render(&mut self, of: &[usize], paint: Option<(usize, usize)>) -> Result<(), Error> {
            let [f, cpu_f] = self.frames(SIZE, of, paint);
            let clean = pattern(SIZE);
            let mut got = Target::from_bytes(SIZE, clean.clone());
            let done = self.call("render", |r| r.render(&f, TILE, &mut got));
            if done.is_err() {
                assert!(
                    got.as_bytes() == clean,
                    "{}: the target written at a failure",
                    self.what
                );
                return done;
            }
            let mut want = Target::from_bytes(SIZE, clean);
            self.cpu.render(&cpu_f, TILE, &mut want).expect("cpu");
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{}: a render: {cmp}", self.what);
            Ok(())
        }

        /// A render in place, its token kept and not waited for.
        fn draw(&mut self, of: &[usize], paint: Option<(usize, usize)>) -> Result<(), Error> {
            let [f, _] = self.frames(SIZE, of, paint);
            let token = self.call("render_in_place", |r| {
                r.render_in_place(&f, TILE, &f.damage)
            })?;
            self.tokens.push(token);
            Ok(())
        }

        /// As [`Self::draw`], then the token's pixels.
        fn show(&mut self, of: &[usize], paint: Option<(usize, usize)>) -> Result<(), Error> {
            self.draw(of, paint)?;
            let token = self.tokens.pop().expect("just drawn");
            let pixels = self.call("try_pixels", |_| token.try_pixels());
            self.tokens.push(token);
            let got = Target::from_bytes(SIZE, pixels?);
            let [_, cpu_f] = self.frames(SIZE, of, paint);
            let mut want = Target::new(SIZE);
            self.cpu.render(&cpu_f, TILE, &mut want).expect("cpu");
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{}: in place: {cmp}", self.what);
            Ok(())
        }

        /// A frame that takes the GPU a while: 2048 × 2048 under 576
        /// rectangles of 160 × 160, in place, not waited for. Its first
        /// call flushes the rectangle's fill apart and waits for it.
        fn long(&mut self) -> Result<(), Error> {
            let x = match self.long {
                Some(x) => x,
                None => {
                    let x = self.add_one(&fill(rect(0, 0, 160, 160), FillRule::NonZero))?;
                    self.flush()?;
                    self.long = Some(x);
                    x
                }
            };
            let size = SurfaceSize::new(2048, 2048);
            let raster = self.held[x].expect("held").0;
            let mut f = Frame::new(size, BACKGROUND);
            for layer in 0..4 {
                for k in 0..144 {
                    let (dx, dy) = (k % 12 * 170 + layer * 7, k / 12 * 170 + layer * 5);
                    f.instances
                        .push(instance(raster, dx, dy, Color::new(230, 40, 160, 255), 0));
                }
            }
            let damage = [Rect::of_surface(size)];
            let token = self.call("the long frame", |r| r.render_in_place(&f, TILE, &damage))?;
            self.tokens.push(token);
            Ok(())
        }

        fn create(&mut self, d: ImageDesc) -> Result<usize, Error> {
            let metal = self.call("create_image", |r| r.create_image(d))?;
            let new = self.images_seen.insert(metal);
            assert!(new, "{}: {metal:?} given twice", self.what);
            let cpu = self.cpu.create_image(d).expect("cpu");
            self.images.push(Image {
                metal,
                cpu,
                desc: d,
            });
            Ok(self.images.len() - 1)
        }

        /// Writes all of image `k`, a color image, with texels made from
        /// `seed`.
        fn write(&mut self, k: usize, seed: u32) -> Result<(), Error> {
            let (d, metal, cpu) = (
                self.images[k].desc,
                self.images[k].metal,
                self.images[k].cpu,
            );
            let bytes: Vec<u8> = (0..d.width * d.height)
                .flat_map(|t| {
                    [
                        ((t * 7 + seed) % 256) as u8,
                        (t % 256) as u8,
                        seed as u8,
                        255,
                    ]
                })
                .collect();
            let all = TexelRect::of_image(d);
            self.call("write_image", |r| r.write_image(metal, all, &bytes))?;
            self.cpu.write_image(cpu, all, &bytes).expect("cpu");
            Ok(())
        }

        /// Renders the rasters `of` into all of image `k`.
        fn render_into(&mut self, k: usize, of: &[usize]) -> Result<(), Error> {
            let (d, metal, cpu) = (
                self.images[k].desc,
                self.images[k].metal,
                self.images[k].cpu,
            );
            let size = SurfaceSize::new(d.width, d.height);
            let [f, cpu_f] = self.frames(size, of, None);
            let render = self.call("render_to_image", |r| {
                r.render_to_image(&f, TILE, &f.damage, metal)
            })?;
            self.renders.push(render);
            let mut t = Target::new(size);
            self.cpu.render(&cpu_f, TILE, &mut t).expect("cpu");
            self.cpu
                .write_image(cpu, TexelRect::of_image(d), t.as_bytes())
                .expect("cpu");
            Ok(())
        }

        /// A pass that encodes nothing.
        fn pass(&mut self, reads: usize, writes: usize) -> Result<(), Error> {
            let (a, b) = (self.images[reads].metal, self.images[writes].metal);
            self.call("image_pass", |r| {
                r.image_pass(&[a], &[b]).map(|p| _ = p.commit())
            })
        }

        /// Uploads `flat` to both.
        fn upload(&mut self, flat: &FlatPath) -> Result<usize, Error> {
            let metal = self.call("upload_flat", |r| r.upload_flat(flat))?;
            let cpu = self.cpu.upload_flat(flat).expect("cpu");
            Ok(self.hold_flat(metal, cpu))
        }

        /// Flat path `k` placed `at` pixels right and down.
        fn place(&mut self, k: usize, at: i64) -> Result<usize, Error> {
            let (flat, cpu) = self.flats[k];
            let id = self.call("rasterize_placed", |r| {
                r.rasterize_placed(flat, &place_at(at))
            })?;
            let cpu = self.cpu.rasterize_placed(cpu, &place_at(at)).expect("cpu");
            Ok(self.hold(id, cpu))
        }

        /// What section 2 says of a failure latched, then a drop:
        ///
        /// - completed stays before the failed value, and exactly the
        ///   values above it up to the last issued are lost;
        /// - every token is refused, and is complete only if it was before
        ///   the failure;
        /// - every call of column (a) fails and commits, waits, encodes and
        ///   reads nothing, a `Target` unwritten; the panicking ones panic;
        /// - every release of a held id is `Ok`, and of one released an
        ///   unknown id;
        /// - the drop returns, and the tokens are refused after it.
        ///
        /// In a `recovered_*` case, a recovery in place of the drop, and
        /// [`afterwards`].
        pub fn end(mut self) {
            let completed = self.refused();
            if recovers() {
                self.recover(false);
                assert_eq!(afterwards(&mut self), Ok(()), "{}: again", self.what);
                self.finish();
                return;
            }
            let what = self.what.clone();
            let start = tally();
            self.releases();
            assert_eq!(
                tally().since(start),
                Tally::default(),
                "{what}: counted by a release while failed"
            );

            let Self {
                r, tokens, renders, ..
            } = self;
            dropped(&what, r);
            for t in &tokens {
                assert_eq!(t.is_complete(), t.value() <= completed, "{what}: {t:?}");
                assert_eq!(t.try_wait(), Err(Error::GpuFailed), "{what}: {t:?}");
                assert_eq!(t.try_pixels(), Err(Error::GpuFailed), "{what}: {t:?}");
            }
            for t in &renders {
                assert_eq!(t.is_complete(), t.value() <= completed, "{what}: {t:?}");
                assert_eq!(t.try_wait(), Err(Error::GpuFailed), "{what}: {t:?}");
            }
        }

        /// The last value issued, while failed: every value above
        /// `completed` up to it is lost, and no later one.
        fn last_issued(&self, completed: TimelineValue) -> TimelineValue {
            let mut issued = completed;
            while self.r.is_lost(issued.next()) {
                issued = issued.next();
            }
            issued
        }

        /// The checks of [`Self::end`] up to the releases; the frozen
        /// completed.
        fn refused(&mut self) -> TimelineValue {
            let what = self.what.clone();
            let failure = self
                .r
                .failure()
                .unwrap_or_else(|| panic!("{what}: nothing latched"));
            assert!(failure.error.contains(HOOK_TEXT), "{what}: {failure:?}");
            let start = tally();
            let completed = self.r.completed();
            if let Some(v) = failure.value {
                assert_eq!(v, completed.next(), "{what}: completed");
            }
            let issued = self.last_issued(completed);
            assert!(
                failure.value.is_none_or(|v| v <= issued),
                "{what}: the failed value is not lost"
            );
            // Of those completed, only what an earlier recovery lost.
            for v in (0..=completed.get()).map(tv) {
                let lost = self.lost.iter().any(|&(a, b)| (a..=b).contains(&v));
                assert_eq!(self.r.is_lost(v), lost, "{what}: {v:?}");
            }
            // The failure comes before the value never issued.
            let above = self.r.try_wait_until(issued.next());
            assert_eq!(above, Err(Error::GpuFailed), "{what}: above issued");

            self.tokens_refused(completed);
            self.calls_refused();

            let counted = tally().since(start);
            assert_eq!(counted, Tally::default(), "{what}: counted while failed");
            assert_eq!(self.r.failure(), Some(failure.clone()), "{what}: replaced");
            assert_eq!(self.r.completed(), completed, "{what}: completed moved");
            assert!(
                (issued == completed || self.r.is_lost(issued)) && !self.r.is_lost(issued.next()),
                "{what}: committed while failed"
            );

            completed
        }

        /// The recovery (section 3), after [`Self::refused`], with section
        /// 2's column (c) checked and the world as new, but for the ids,
        /// tokens and values of before; how long the call took. `released`:
        /// every id is released first, else held.
        fn recover(&mut self, released: bool) -> Duration {
            let what = format!("{}: the recovery", self.what);
            let completed = self.r.completed();
            let issued = self.last_issued(completed);
            if released {
                self.releases();
            }
            // Hooks, which a recovery leaves as they are.
            self.r.hold_images(false);
            self.r.force_error_word(false);
            self.r.lose_at_recovery(self.lose);

            let start = tally();
            let began = Instant::now();
            assert_eq!(self.r.recover(), Ok(()), "{what}");
            let took = began.elapsed();
            assert_eq!(tally().since(start), Tally::default(), "{what}: counted");

            if issued > completed {
                self.lost.push((completed.next(), issued));
            }
            assert_eq!(self.r.failure(), None, "{what}");
            assert_eq!(self.r.completed(), issued, "{what}: completed");
            for v in (0..=issued.get() + 1).map(tv) {
                let lost = self.lost.iter().any(|&(a, b)| (a..=b).contains(&v));
                assert_eq!(self.r.is_lost(v), lost, "{what}: {v:?}");
            }
            assert_eq!(self.r.try_wait_until(issued), Ok(()), "{what}");
            self.r.wait_until(issued);
            let text = panic_text(&what, || _ = self.r.try_wait_until(issued.next()));
            assert!(
                text.contains("above the last value issued"),
                "{what}: {text}"
            );
            assert_eq!(self.r.queued_fills(), 0, "{what}: queued");
            assert_eq!(self.r.pool_estimated_ends(), (0, 0), "{what}: the pool");
            assert_eq!(self.r.recover(), Ok(()), "{what}: again");

            self.old_rasters = self.rasters_seen.iter().copied().collect();
            self.old_flats = self.flats_seen.iter().copied().collect();
            self.old_images = self.images_seen.iter().copied().collect();
            for t in std::mem::take(&mut self.tokens) {
                let done = t.value() <= completed;
                self.old_tokens.push((t, done));
            }
            for t in std::mem::take(&mut self.renders) {
                let done = t.value() <= completed;
                self.old_renders.push((t, done));
            }
            self.held.clear();
            self.flats.clear();
            self.images.clear();
            self.cpu = CpuRenderer::new();
            self.long = None;
            self.met = None;
            self.again = true;
            self.base = (self.r.pool_log(), self.r.image_log());
            self.old_refused();
            took
        }

        /// Every id of before the last recovery is unknown, and every lost
        /// token refused; none of it encodes, waits or reads.
        fn old_refused(&mut self) {
            let what = format!("{}: from before a recovery", self.what);
            let start = tally();
            for &raster in &self.old_rasters {
                let unknown = Error::UnknownRaster {
                    raster,
                    instance: None,
                };
                let value = self.r.raster_value(raster).err();
                assert_eq!(value, Some(unknown), "{what}: raster_value");
                assert_eq!(self.r.ready_at(raster), Err(unknown), "{what}: ready_at");
                assert_eq!(self.r.release(raster), Err(unknown), "{what}: release");
                assert!(self.r.bytes(raster).is_err(), "{what}: bytes");
            }
            for &flat in &self.old_flats {
                let unknown = Error::UnknownFlat(flat);
                let placed = self.r.rasterize_placed(flat, &place_at(0));
                assert_eq!(placed, Err(unknown), "{what}: rasterize_placed");
                assert_eq!(self.r.release_flat(flat), Err(unknown), "{what}");
                assert!(self.r.flat_bytes(flat).is_err(), "{what}: flat_bytes");
            }
            for &image in &self.old_images {
                let unknown = Error::UnknownImage { image, paint: None };
                let written = self
                    .r
                    .write_image(image, TexelRect::new(0, 0, 1, 1), &[0; 4]);
                assert_eq!(written, Err(unknown), "{what}: write_image");
                let pass = self.r.image_pass(&[image], &[]).err();
                assert_eq!(pass, Some(unknown), "{what}: image_pass");
                assert_eq!(self.r.release_image(image), Err(unknown), "{what}");
            }

            // Frames that name one.
            let clean = pattern(SIZE);
            let mut target = Target::from_bytes(SIZE, clean.clone());
            if let Some(&raster) = self.old_rasters.last() {
                let mut f = Frame::new(SIZE, BACKGROUND);
                f.instances = vec![whole(raster, Color::WHITE, 255)];
                f.damage = vec![Rect::of_surface(SIZE)];
                let unknown = Error::UnknownRaster {
                    raster,
                    instance: Some(0),
                };
                let drawn = self.r.render(&f, TILE, &mut target);
                assert_eq!(drawn, Err(unknown), "{what}: render");
                let drawn = self.r.render_in_place(&f, TILE, &f.damage).err();
                assert_eq!(drawn, Some(unknown), "{what}: render_in_place");
            }
            let held = self.held.iter().flatten().next().copied();
            if let (Some(&image), Some((raster, _))) = (self.old_images.last(), held) {
                let mut f = Frame::new(SIZE, BACKGROUND);
                f.instances = vec![whole(raster, Color::WHITE, 255)];
                f.paints = vec![plain_paint(image, desc(1, 1, ImageKind::Color), true)];
                f.damage = vec![Rect::of_surface(SIZE)];
                let drawn = self.r.render(&f, TILE, &mut target);
                let unknown = Error::UnknownImage {
                    image,
                    paint: Some(0),
                };
                assert_eq!(drawn, Err(unknown), "{what}: a paint");
            }
            assert!(target.as_bytes() == clean, "{what}: the target written");

            for (t, done) in &self.old_tokens {
                let what = format!("{what}: {t:?}");
                assert_eq!(t.is_complete(), *done, "{what}: is_complete");
                if !done {
                    token_lost(&what, &self.r, t);
                }
            }
            for (t, done) in &self.old_renders {
                let what = format!("{what}: {t:?}");
                assert_eq!(t.is_complete(), *done, "{what}: is_complete");
                if !done {
                    assert_eq!(t.try_wait(), Err(Error::GpuFailed), "{what}");
                    assert_eq!(panic_text(&what, || t.wait()), LOST_TEXT, "{what}");
                }
            }
            assert_eq!(tally().since(start), Tally::default(), "{what}: counted");
        }

        /// The end of a renderer that recovered and drew: what is from
        /// before is still refused, and the drop is as any.
        fn finish(mut self) {
            assert_eq!(self.r.failure(), None, "{}: at its end", self.what);
            self.old_refused();
            let Self {
                what,
                r,
                tokens,
                old_tokens,
                ..
            } = self;
            dropped(&what, r);
            for t in &tokens {
                assert_eq!(t.try_wait(), Ok(()), "{what}: {t:?} after the drop");
            }
            for (t, done) in &old_tokens {
                assert_eq!(t.is_complete(), *done, "{what}: {t:?} after the drop");
                if !done {
                    assert_eq!(t.try_wait(), Err(Error::GpuFailed), "{what}: {t:?}");
                }
            }
        }

        /// The rasters `of` drawn in place on all of a surface of `size`;
        /// the token, and `cpu`'s pixels.
        fn token(&mut self, size: SurfaceSize, of: &[usize]) -> Result<(InPlace, Vec<u8>), Error> {
            let [f, cpu_f] = self.frames(size, of, None);
            let token = self.call("render_in_place", |r| {
                r.render_in_place(&f, TILE, &f.damage)
            })?;
            let mut want = Target::new(size);
            self.cpu.render(&cpu_f, TILE, &mut want).expect("cpu");
            Ok((token, want.as_bytes().to_vec()))
        }

        /// Image `image` painted through raster `cover` in `color`, on a
        /// dark background, in both.
        fn paint(&mut self, cover: usize, image: usize, color: Color) -> Result<(), Error> {
            let i = &self.images[image];
            let (id, cpu_id) = self.held[cover].expect("a held raster");
            let [f, cpu_f] = [(id, i.metal), (cpu_id, i.cpu)].map(|(raster, image)| {
                let mut f = Frame::new(SIZE, Color::new(20, 40, 60, 255));
                f.instances = vec![whole(raster, color, 255)];
                f.paints = vec![plain_paint(image, i.desc, false)];
                f.damage = vec![Rect::of_surface(SIZE)];
                f
            });
            let mut got = Target::new(SIZE);
            self.call("a paint", |r| r.render(&f, TILE, &mut got))?;
            let mut want = Target::new(SIZE);
            self.cpu.render(&cpu_f, TILE, &mut want).expect("cpu");
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{}: image {image} painted: {cmp}", self.what);
            Ok(())
        }

        fn tokens_refused(&self, completed: TimelineValue) {
            let r = &self.r;
            for t in &self.tokens {
                let what = format!("{}: {t:?}", self.what);
                let done = t.value() <= completed;
                assert_eq!(r.is_lost(t.value()), !done, "{what}: lost");
                assert_eq!(t.is_complete(), done, "{what}: is_complete");
                assert_eq!(t.try_wait(), Err(Error::GpuFailed), "{what}");
                assert_eq!(t.try_pixels().err(), Some(Error::GpuFailed), "{what}");
                let buffer = r.try_in_place_buffer(t).err();
                assert_eq!(buffer, Some(Error::GpuFailed), "{what}: buffer");
                assert_wrapper(&what, || t.wait());
                assert_wrapper(&what, || drop(t.pixels()));
                assert_wrapper(&what, || _ = r.in_place_buffer(t));
            }
            for t in &self.renders {
                let what = format!("{}: {t:?}", self.what);
                let done = t.value() <= completed;
                assert_eq!(r.is_lost(t.value()), !done, "{what}: lost");
                assert_eq!(t.is_complete(), done, "{what}: is_complete");
                assert_eq!(t.try_wait(), Err(Error::GpuFailed), "{what}");
                assert_wrapper(&what, || t.wait());
            }
        }

        fn calls_refused(&mut self) {
            let what = self.what.clone();
            let all = self.all();
            let [f, _] = self.frames(SIZE, &all, None);
            let clean = pattern(SIZE);
            let mut target = Target::from_bytes(SIZE, clean.clone());
            let square = squares(1).remove(0);
            let path = flat_square();
            let checked = CheckedFlat::new(path.clone()).expect("a valid path");
            let placed = place_at(1);
            let witness = CheckedPlaced::new(checked.figures(), placed).expect("in range");
            let raster = all.first().map(|&k| self.held[k].expect("held").0);
            let flat = self.flats.first().map(|&(id, _)| id);
            let image = self.images.first().map(|i| (i.metal, i.desc));
            let r = &mut self.r;

            let refused = |name: &str, error: Option<Error>| {
                assert_eq!(error, Some(Error::GpuFailed), "{what}: {name} while failed");
            };
            refused("rasterize", r.rasterize(&square).err());
            refused("rasterize_all", r.rasterize_all(&squares(3)).err());
            refused("rasterize_all of none", r.rasterize_all(&[]).err());
            refused("upload_flat", r.upload_flat(&path).err());
            refused("upload_checked", r.upload_checked(&checked).err());
            if let Some(flat) = flat {
                refused("rasterize_placed", r.rasterize_placed(flat, &placed).err());
                refused(
                    "rasterize_placed_all",
                    r.rasterize_placed_all(&[(flat, placed)]).err(),
                );
                refused(
                    "rasterize_checked_all",
                    r.rasterize_checked_all(&[(flat, witness)]).err(),
                );
                assert!(r.flat_bytes(flat).is_ok(), "{what}: flat_bytes");
            }
            refused(
                "create_image",
                r.create_image(desc(4, 4, ImageKind::Color)).err(),
            );
            if let Some((image, d)) = image {
                let bytes = vec![0; 4 * d.width as usize * d.height as usize];
                let all = TexelRect::of_image(d);
                refused("write_image", r.write_image(image, all, &bytes).err());
                refused("image_pass", r.image_pass(&[image], &[image]).err());
                let size = SurfaceSize::new(d.width, d.height);
                let mut into = Frame::new(size, BACKGROUND);
                into.damage = vec![Rect::of_surface(size)];
                refused(
                    "render_to_image",
                    r.render_to_image(&into, TILE, &into.damage, image).err(),
                );
            }
            refused("image_pass of none", r.image_pass(&[], &[]).err());
            if let Some(raster) = raster {
                refused("raster_value", r.raster_value(raster).err());
                refused("ready_at", r.ready_at(raster).err());
                assert!(r.bytes(raster).is_ok(), "{what}: bytes");
            }
            refused("render", r.render(&f, TILE, &mut target).err());
            assert!(target.as_bytes() == clean, "{what}: the target written");
            refused(
                "render_in_place",
                r.render_in_place(&f, TILE, &f.damage).err(),
            );
            refused(
                "render_in_place, no damage",
                r.render_in_place(&f, TILE, &[]).err(),
            );
            // Invalid input: the failure comes first (section 2, (a)).
            let raster = RasterId(u32::MAX - 1);
            let (flat, image) = (FlatId(u32::MAX - 1), ImageId(u32::MAX - 1));
            refused("raster_value, unknown", r.raster_value(raster).err());
            refused("ready_at, unknown", r.ready_at(raster).err());
            refused(
                "rasterize_placed, unknown",
                r.rasterize_placed(flat, &placed).err(),
            );
            refused(
                "write_image, unknown",
                r.write_image(image, TexelRect::new(0, 0, 1, 1), &[0; 4])
                    .err(),
            );
            refused(
                "image_pass, unknown",
                r.image_pass(&[image], &[image]).err(),
            );
            refused(
                "create_image, empty",
                r.create_image(desc(0, 0, ImageKind::Color)).err(),
            );
            let mut naming = Frame::new(SIZE, BACKGROUND);
            naming.instances = vec![whole(raster, Color::WHITE, 255)];
            naming.damage = vec![Rect::of_surface(SIZE)];
            refused(
                "render, unknown",
                r.render(&naming, TILE, &mut target).err(),
            );
            refused(
                "render_in_place, unknown",
                r.render_in_place(&naming, TILE, &naming.damage).err(),
            );
            let mut small = Target::new(SurfaceSize::new(16, 16));
            refused("render, another size", r.render(&f, TILE, &mut small).err());
            assert!(target.as_bytes() == clean, "{what}: the target written");
            refused("try_flush", r.try_flush().err());
            refused(
                "try_wait_until",
                r.try_wait_until(TimelineValue::ZERO).err(),
            );
            assert_wrapper(&format!("{what}: flush"), || r.flush());
            assert_wrapper(&format!("{what}: wait_until"), || {
                r.wait_until(TimelineValue::ZERO);
            });
        }

        fn releases(&mut self) {
            let what = &self.what;
            for (raster, _) in self.held.iter().flatten().copied() {
                let unknown = Error::UnknownRaster {
                    raster,
                    instance: None,
                };
                assert_eq!(self.r.release(raster), Ok(()), "{what}: {raster:?}");
                assert_eq!(self.r.release(raster), Err(unknown), "{what}: twice");
                assert!(self.r.bytes(raster).is_err(), "{what}: held after it");
            }
            for &(flat, _) in &self.flats {
                assert_eq!(self.r.release_flat(flat), Ok(()), "{what}: {flat:?}");
                let twice = self.r.release_flat(flat);
                assert_eq!(twice, Err(Error::UnknownFlat(flat)), "{what}: twice");
            }
            for i in &self.images {
                let image = i.metal;
                assert_eq!(self.r.release_image(image), Ok(()), "{what}: {image:?}");
                let twice = self.r.release_image(image);
                assert!(
                    matches!(twice, Err(Error::UnknownImage { .. })),
                    "{what}: twice: {twice:?}"
                );
            }
        }
    }

    /// Drops `r`, which waits for nothing long.
    fn dropped(what: &str, r: MetalRenderer) {
        let dropping = Instant::now();
        drop(r);
        assert!(
            dropping.elapsed() < Duration::from_secs(10),
            "{what}: the drop took {:?}",
            dropping.elapsed()
        );
    }

    /// `t`, lost before a recovery of `r`, or its target written by a lost
    /// render: every call that would give its pixels fails.
    fn token_lost(what: &str, r: &MetalRenderer, t: &InPlace) {
        assert_eq!(t.try_wait(), Err(Error::GpuFailed), "{what}");
        assert_eq!(t.try_pixels(), Err(Error::GpuFailed), "{what}");
        let buffer = r.try_in_place_buffer(t).err();
        assert_eq!(buffer, Some(Error::GpuFailed), "{what}: buffer");
        assert_eq!(panic_text(what, || t.wait()), LOST_TEXT, "{what}");
        assert_eq!(panic_text(what, || drop(t.pixels())), LOST_TEXT, "{what}");
        let text = panic_text(what, || _ = r.in_place_buffer(t));
        assert_eq!(text, LOST_TEXT, "{what}: buffer");
    }

    // ------------------------------------------------------ the sweeps

    /// A script: calls until the first that meets the failure.
    type Script = fn(&mut World) -> Result<(), Error>;

    /// Runs `script` on a renderer of `make` with its first command buffer
    /// failed, then on another with its second failed, and so on until one
    /// runs to its end. `inner`: whether some command buffer of the script
    /// is to have no value. A script commits the same command buffers each
    /// time, so the failed values are 1, 2, 3 up to the last issued.
    ///
    /// In a `recovered_*` case each renderer goes on: see [`go_on`].
    fn sweep(name: &str, make: impl Fn() -> MetalRenderer, script: Script, inner: bool) {
        let mut values = Vec::new();
        let mut without = 0;
        for n in 1..=MOST {
            let what = format!("{name}, command buffer {n} failed");
            let mut w = World::new(&what, make());
            w.r.fail_commit(n);
            if script(&mut w).is_ok() {
                assert_eq!(w.r.failure(), None, "{what}: not met");
                let issued: Vec<u64> = (1..=w.r.completed().get()).collect();
                assert_eq!(values, issued, "{name}: the values failed, and issued");
                assert_eq!(without > 0, inner, "{name}: {without} without a value");
                println!("{name}: {} values, {without} without", values.len());
                return;
            }
            let (met, _) = w.met.clone().expect("a failure met");
            match w.r.failure().expect("latched").value {
                Some(v) => values.push(v.get()),
                None => without += 1,
            }
            println!("{what}: {:?}, met by {met}", w.r.failure());
            if recovers() {
                w.refused();
                go_on(w, n, script);
            } else {
                w.end();
            }
        }
        panic!("{name}: more than {MOST} command buffers");
    }

    /// Recovers `w`, failed at command buffer `n` of `script`, and runs the
    /// script again with the same one failed (if it still commits as many:
    /// what grew does not grow again), recovers and fails its first,
    /// recovers and runs it to its end. The ids are held at one recovery
    /// and released before the next.
    fn go_on(mut w: World, n: u64, script: Script) {
        let what = w.what.clone();
        let mut released = n.is_multiple_of(2);
        for fail in [n, 1] {
            w.recover(released);
            released = !released;
            w.what = format!("{what}, then {fail}");
            w.r.fail_commit(fail);
            if script(&mut w).is_ok() {
                assert!(fail > 1, "{}: nothing committed", w.what);
                w.r.fail_commit(0);
                w.finish();
                return;
            }
            w.refused();
        }
        w.recover(released);
        w.what = format!("{what}, then none");
        assert_eq!(script(&mut w), Ok(()), "{}", w.what);
        w.finish();
    }

    /// Drawn by a renderer that recovered, at [`Stages::All`]: every kind
    /// of thing it holds, made again.
    pub fn afterwards(w: &mut World) -> Result<(), Error> {
        plain(w)?;
        let cover = w.add(&[cover_fill()])?;
        let unwritten = w.create(desc(13, 9, ImageKind::Color))?;
        w.paint(cover, unwritten, Color::WHITE)?;
        let a = w.create(desc(16, 16, ImageKind::Color))?;
        w.write(a, 7)?;
        w.show(&[], Some((cover, a)))?;
        let flat = w.upload(&flat_square())?;
        let placed = w.place(flat, 3)?;
        w.value(placed)?;
        w.render_into(unwritten, &[placed])?;
        w.paint(cover, unwritten, Color::WHITE)?;
        w.render(&w.all(), None)
    }

    fn plain(w: &mut World) -> Result<(), Error> {
        let a = w.add_one(&squares(1)[0])?;
        let b = w.add(&squares(5))?;
        w.render(&[a, b, b + 1], None)?;
        w.draw(&w.all(), None)?;
        w.draw(&[b + 2], None)?;
        w.show(&w.all(), None)?;
        w.flush()?;
        let c = w.add(&squares(2))?;
        w.flush()?;
        w.value(c)?;
        let d = w.add_one(&squares(2)[1])?;
        w.value(d)?;
        w.add_one(&squares(3)[2])?;
        w.flush_unwaited()?;
        w.draw(&w.all(), None)?;
        w.release([a, b])?;
        let issued = w.tokens.last().expect("drawn").value();
        w.call("try_wait_until", |r| r.try_wait_until(issued))?;
        w.render(&w.all(), None)
    }

    /// The piece capacity of four squares, early flushes on, by capacity
    /// alone until the script sets a floor.
    fn early_world() -> MetalRenderer {
        let mut r = fresh(Stages::All);
        r.force_piece_capacity(64);
        r.set_early(true);
        r.set_tail_floor(u32::MAX);
        r
    }

    fn early(w: &mut World) -> Result<(), Error> {
        w.r.set_tail_floor(u32::MAX);
        w.add(&squares(10))?;
        w.render(&w.all(), None)?;
        assert_eq!(w.r.flush_log().early, 2, "{}: T1s", w.what);
        // All but two released, so that the next group's first early flush
        // carries a compaction.
        w.release(0..8)?;
        let before = w.r.pool_log().compactions;
        w.add(&squares(6))?;
        assert_eq!(
            w.r.pool_log().compactions,
            before + 1,
            "{}: an early flush's compaction",
            w.what
        );
        w.render(&w.all(), None)?;
        w.r.set_tail_floor(32);
        w.add(&squares(3))?;
        assert_eq!(w.r.queued_fills(), 0, "{}: T2", w.what);
        w.add_one(&squares(1)[0])?;
        w.render(&w.all(), None)
    }

    fn compaction(w: &mut World) -> Result<(), Error> {
        w.add(&tall(8))?;
        w.render(&w.all(), None)?;
        w.release(0..6)?;
        w.add(&squares(2))?;
        w.render(&w.all(), None)?;
        assert_eq!(w.compactions(), 1, "{}: a render's", w.what);
        w.add(&tall(8))?;
        w.render(&w.all(), None)?;
        w.release(10..18)?;
        w.flush()?;
        assert_eq!(w.compactions(), 2, "{}: alone", w.what);
        w.value(6)?;
        w.add(&tall(8))?;
        w.render(&w.all(), None)?;
        w.release(18..26)?;
        let last = w.add_one(&squares(1)[0])?;
        w.value(last)?;
        assert_eq!(w.compactions(), 3, "{}: a flush's", w.what);
        w.render(&w.all(), None)
    }

    /// A pool of one entry and one row word.
    fn small_pool(stages: Stages) -> MetalRenderer {
        let mut r = fresh(stages);
        r.force_pool_capacity(1, 1);
        r
    }

    /// After a recovery the pool has grown already, in part or in full.
    fn growth(w: &mut World) -> Result<(), Error> {
        w.add(&squares(2))?;
        w.render(&w.all(), None)?;
        let first = w.grows();
        assert!(w.again || first >= 1, "{}: no growth", w.what);
        w.add(&tall(6))?;
        w.flush()?;
        let second = w.grows();
        assert!(w.again || second > first, "{}: no second growth", w.what);
        w.add(&tall(40))?;
        w.show(&w.all(), None)?;
        assert!(w.again || w.grows() > second, "{}: no third", w.what);
        w.render(&w.all(), None)
    }

    fn chunked_world() -> MetalRenderer {
        let mut r = small_pool(Stages::All);
        r.force_piece_capacity(64);
        r
    }

    fn chunked(w: &mut World) -> Result<(), Error> {
        let over = tall(1);
        let fills = [squares(2), over.clone(), squares(1)].concat();
        w.add(&fills)?;
        w.render(&w.all(), None)?;
        assert_eq!(w.r.flush_log().chunked_fills, 1, "{}", w.what);
        let k = w.add(&over)?;
        w.flush()?;
        w.value(k)?;
        w.add(&[over.clone(), over].concat())?;
        w.show(&w.all(), None)?;
        w.render(&w.all(), None)
    }

    /// The largest diagonal there and back ten times, whose pieces cancel,
    /// and a square: over 2^21 pieces, the most one merge holds, while the
    /// partial sums of a chunk are one diagonal's at most.
    fn over_a_merge() -> PreparedFill {
        const M: i32 = 1 << 20;
        let mut segments = Vec::new();
        for _ in 0..10 {
            segments.push(Segment::new(-M, -M, M, M));
            segments.push(Segment::new(M, M, -M, -M));
        }
        segments.extend(rect(2, 2, 40, 40));
        fill(segments, FillRule::NonZero)
    }

    fn chunked_inner(w: &mut World) -> Result<(), Error> {
        w.add(&[squares(1), vec![over_a_merge()]].concat())?;
        w.render(&w.all(), None)?;
        assert_eq!(w.r.flush_log().chunked_fills, 1, "{}", w.what);
        assert!(
            w.r.flush_log().command_buffers >= 2,
            "{}: no inner command buffer: {:?}",
            w.what,
            w.r.flush_log()
        );
        w.render(&w.all(), None)
    }

    /// An image pool with room for one image of 16 × 16 texels, not two.
    fn image_world() -> MetalRenderer {
        let mut r = fresh(Stages::All);
        r.force_image_pool(300);
        r
    }

    fn images(w: &mut World) -> Result<(), Error> {
        let cover = w.add(&[cover_fill()])?;
        let first = w.add(&squares(3))?;
        let square = desc(16, 16, ImageKind::Color);
        let a = w.create(square)?;
        w.write(a, 3)?;
        w.render(&[first], Some((cover, a)))?;
        // Staged as behind a command buffer in flight, uploaded by the
        // next frame that paints it.
        w.r.hold_images(true);
        w.write(a, 90)?;
        w.r.hold_images(false);
        w.show(&[first + 1], Some((cover, a)))?;
        let uploads = w.r.image_log().upload_dispatches - w.base.1.upload_dispatches;
        assert_eq!(uploads, 1, "{}", w.what);
        // The pool grows, its copy at the head of the next frame that
        // names an image.
        let b = w.create(square)?;
        let grows = w.r.image_log().grows - w.base.1.grows;
        assert!(grows == 1 || (w.again && grows == 0), "{}: {grows}", w.what);
        w.draw(&[first], Some((cover, a)))?;
        let copies = w.r.image_log().copy_dispatches - w.base.1.copy_dispatches;
        assert_eq!(copies, u64::from(grows), "{}", w.what);
        w.render_into(b, &[first, first + 1])?;
        let render = w.renders.pop().expect("rendered into");
        let waited = w.call("ImageRender::try_wait", |_| render.try_wait());
        w.renders.push(render);
        waited?;
        w.pass(a, b)?;
        w.render_into(a, &[first + 2])?;
        w.render(&[first], Some((cover, b)))?;
        w.render(&[], Some((cover, a)))
    }

    /// A square of 10 pixels, in subpixels.
    fn flat_square() -> FlatPath {
        flat_of(vec![[0, 0], [320, 0], [320, 320], [0, 320]], vec![4])
    }

    /// `k` pixels right and down.
    fn place_at(k: i64) -> Placed {
        Placed {
            a: UNIT.a,
            c: [(32 * k) << K, (32 * k) << K],
        }
    }

    /// Early flushes at the end of every batch call.
    fn flat_world() -> MetalRenderer {
        let mut r = fresh(Stages::All);
        r.set_early(true);
        r.set_tail_floor(1);
        r
    }

    fn flat(w: &mut World) -> Result<(), Error> {
        let path = flat_square();
        let k = w.upload(&path)?;
        let (id, cpu) = w.flats[k];
        // One at a time: queued, then the render's.
        let one = w.call("rasterize_placed", |r| r.rasterize_placed(id, &place_at(2)))?;
        let want = w.cpu.rasterize_placed(cpu, &place_at(2)).expect("cpu");
        w.hold(one, want);
        w.render(&w.all(), None)?;
        let batch: Vec<Placed> = (0..4).map(place_at).collect();
        let pairs = |id: FlatId| batch.iter().map(|&p| (id, p)).collect::<Vec<_>>();
        let many = w.call("rasterize_placed_all", |r| {
            r.rasterize_placed_all(&pairs(id))
        })?;
        let want = w.cpu.rasterize_placed_all(&pairs(cpu)).expect("cpu");
        for (id, cpu) in many.into_iter().zip(want) {
            w.hold(id, cpu);
        }
        assert_eq!(w.r.queued_fills(), 0, "{}: T2", w.what);
        let checked = CheckedFlat::new(path).expect("a valid path");
        let up = w.call("upload_checked", |r| r.upload_checked(&checked))?;
        let cpu_up = w.cpu.upload_checked(&checked).expect("cpu");
        w.hold_flat(up, cpu_up);
        let witness = |id| {
            let placed = CheckedPlaced::new(checked.figures(), place_at(5)).expect("in range");
            [(id, placed)]
        };
        let last = w.call("rasterize_checked_all", |r| {
            r.rasterize_checked_all(&witness(up))
        })?;
        let want = w.cpu.rasterize_checked_all(&witness(cpu_up)).expect("cpu");
        for (id, cpu) in last.into_iter().zip(want) {
            w.hold(id, cpu);
        }
        w.value(w.held.len() - 1)?;
        w.show(&w.all(), None)?;
        w.render(&w.all(), None)
    }

    /// A pool that has to grow, and bands of at most 16 keys.
    fn banded_world(stages: Stages) -> MetalRenderer {
        let mut r = small_pool(stages);
        r.force_key_capacity(16);
        r
    }

    fn below_all(w: &mut World) -> Result<(), Error> {
        for f in &squares(3) {
            w.add_one(f)?;
        }
        w.add(&squares(21))?;
        assert!(w.again || w.grows() >= 1, "{}: no growth", w.what);
        w.render(&w.all(), None)?;
        assert!(w.r.key_log().passes.len() >= 2, "{}: no bands", w.what);
        w.show(&w.all(), None)?;
        w.value(0)?;
        w.release(0..20)?;
        w.render(&w.all(), None)?;
        w.add_one(&tall(1)[0])?;
        w.render(&w.all(), None)
    }

    // ------------------------------------------------------ where it is met

    /// Repeats `case`, which says whether the work it needs ran long enough
    /// for the call it is about to meet the failure (else a poll before it
    /// had), until it did.
    fn repeated(name: &str, case: impl Fn(&str) -> bool) {
        for rep in 0..REPS {
            if case(&format!("{name}, repetition {rep}")) {
                println!("{name}: met at repetition {rep}");
                return;
            }
        }
        panic!("{name}: never met in {REPS} repetitions");
    }

    fn met_by_a_render() {
        for error_word in [false, true] {
            let what = format!("a render, error word {error_word}");
            let mut w = World::new(&what, fresh(Stages::All));
            w.add(&squares(3)).expect("queued");
            w.r.force_error_word(error_word);
            w.r.fail_commit(1);
            assert_eq!(w.render(&[0, 1, 2], None), Err(Error::GpuFailed));
            assert_eq!(w.r.failure().expect("latched").value, Some(tv(1)));
            let (_, counted) = w.met.clone().expect("met");
            assert_eq!(counted.bytes_read, 0, "{what}: read at a failure");
            assert_eq!(counted.waits, 1, "{what}: waits");
            w.end();
        }
    }

    fn met_by_a_frame_slot() {
        repeated("a frame slot's wait", |what| {
            let mut w = World::new(what, fresh(Stages::All));
            w.add(&squares(2)).expect("queued");
            w.flush().expect("nothing fails yet");
            w.long()
                .and_then(|()| {
                    w.r.fail_commit(1);
                    w.long()
                })
                .expect("the first of two does not fail");
            // Both slots are taken: the third waits for the first, the
            // fourth for the second.
            let met = w.draw(&[0], None).and_then(|()| w.render(&[0, 1], None));
            assert_eq!(met, Err(Error::GpuFailed), "{what}");
            let seen = w.met_waiting("render_in_place") || w.met_waiting("render");
            w.end();
            seen
        });
    }

    fn met_by_a_staging_set() {
        repeated("a staging set's wait", |what| {
            let mut w = World::new(what, fresh(Stages::All));
            let script = |w: &mut World| {
                w.long()?;
                w.add(&squares(1))?;
                w.r.fail_commit(1);
                w.flush_unwaited()?;
                w.add(&squares(1))?;
                w.flush_unwaited()?;
                w.add(&squares(1))?;
                w.draw(&[1, 2, 3], None)
            };
            let met = script(&mut w).and_then(|()| w.render(&[1], None));
            assert_eq!(met, Err(Error::GpuFailed), "{what}");
            // The value of the first of the two flushes: after the long
            // frame's rectangle and the frame.
            let failed = w.r.failure().expect("latched").value;
            assert_eq!(failed, Some(tv(3)), "{what}");
            let seen = w.met_waiting("render_in_place");
            w.end();
            seen
        });
    }

    /// Eight tall rectangles learned; the long frame; a square flushed and
    /// not waited for; the eight released, a compaction due; a fill queued
    /// for the render that settles it.
    fn to_settle(w: &mut World, fail: bool) -> Result<(), Error> {
        let a = w.add(&tall(8))?;
        w.render(&w.all(), None)?;
        w.value(a)?;
        w.long()?;
        w.add(&squares(1))?;
        if fail {
            w.r.fail_commit(1);
        }
        w.flush_unwaited()?;
        // The long frame's rectangle is learned: more is released than it.
        w.release(a..a + 8)?;
        w.add(&squares(1))?;
        let settled: Vec<usize> = w.all().into_iter().filter(|k| Some(*k) != w.long).collect();
        w.render(&settled, None)
    }

    fn met_by_a_settling() {
        let mut w = World::new("a settling that does not fail", fresh(Stages::All));
        to_settle(&mut w, false).expect("nothing fails");
        assert_eq!(w.r.pool_log().compactions, 1, "{}", w.what);
        drop(w);
        repeated("a settling's wait", |what| {
            let mut w = World::new(what, fresh(Stages::All));
            assert_eq!(to_settle(&mut w, true), Err(Error::GpuFailed), "{what}");
            assert_eq!(w.r.pool_log().compactions, 0, "{what}: compacted");
            let seen = w.met_waiting("render");
            w.end();
            seen
        });
    }

    fn met_by_raster_value() {
        repeated("raster_value of a held raster", |what| {
            let mut w = World::new(what, fresh(Stages::All));
            w.long().expect("nothing fails yet");
            let u = w.add(&squares(1)).expect("queued");
            w.r.fail_commit(1);
            w.flush_unwaited().expect("not finished");
            assert_eq!(w.value(u), Err(Error::GpuFailed), "{what}");
            let (_, counted) = w.met.clone().expect("met");
            assert_eq!(counted.bytes_read, 0, "{what}: read at a failure");
            let seen = w.met_waiting("raster_value");
            w.end();
            seen
        });
        // Queued: the call's own flush fails, and its wait is the first
        // that can see it.
        let what = "raster_value of a queued fill";
        let mut w = World::new(what, fresh(Stages::All));
        let u = w.add(&squares(1)).expect("queued");
        w.r.fail_commit(1);
        assert_eq!(w.value(u), Err(Error::GpuFailed), "{what}");
        let (_, counted) = w.met.clone().expect("met");
        assert_eq!((counted.bytes_read, counted.waits), (0, 1), "{what}");
        w.end();
    }

    fn met_by_the_early_guard() {
        let mut met = 0;
        for rep in 0..REPS {
            let what = format!("the early guard, repetition {rep}");
            let mut w = World::new(&what, early_world());
            w.r.fail_commit(1);
            w.add(&squares(6)).expect("one early flush, not finished");
            assert_eq!(w.r.queued_fills(), 2, "{what}: no T1");
            let_it_end();
            assert_eq!(w.r.failure(), None, "{what}: seen without a poll");
            if w.add(&squares(4)).is_err() {
                let (_, counted) = w.met.clone().expect("met");
                assert_eq!(counted, Tally::default(), "{what}: waited or read");
                met += 1;
            } else {
                assert_eq!(w.render(&w.all(), None), Err(Error::GpuFailed), "{what}");
            }
            assert_eq!(w.r.failure().expect("latched").value, Some(tv(1)));
            w.end();
            if met > 0 {
                return;
            }
        }
        panic!("the early guard never met the failure");
    }

    fn met_by_a_release() {
        for rep in 0..REPS {
            let what = format!("a release, repetition {rep}");
            let mut w = World::new(&what, fresh(Stages::All));
            w.add(&squares(3)).expect("queued");
            w.r.fail_commit(1);
            if w.draw(&[0, 1, 2], None).is_err() {
                continue;
            }
            let_it_end();
            // The checks are the helper's: `Ok`, no wait, no byte read.
            let met = w.release([1]).is_err();
            if !met {
                until_latched(&what, &w.r);
            }
            assert_eq!(w.r.failure().expect("latched").value, Some(tv(1)));
            w.end();
            if met {
                return;
            }
        }
        panic!("a release never met the failure");
    }

    /// Makes a world with `make`, whose last call commits a failed command
    /// buffer without waiting, until that call does not see it end.
    fn until_unseen(what: &str, make: impl Fn(&mut World) -> Result<(), Error>) -> World {
        for _ in 0..REPS {
            let mut w = World::new(what, fresh(Stages::All));
            w.add(&squares(3)).expect("queued");
            if make(&mut w).is_ok() {
                return w;
            }
            assert!(w.r.failure().is_some(), "{what}: nothing latched");
        }
        panic!("{what}: the call always saw its own command buffer end");
    }

    /// A renderer with a render in place, its first command buffer, failed
    /// and not seen.
    fn unseen(what: &str) -> World {
        until_unseen(what, |w| {
            w.r.fail_commit(1);
            w.draw(&[0, 1, 2], None)
        })
    }

    /// As [`unseen`], with a render into an image, the second command
    /// buffer.
    fn unseen_image(what: &str) -> World {
        until_unseen(what, |w| {
            w.flush()?;
            let k = w.create(desc(16, 16, ImageKind::Color))?;
            w.r.fail_commit(1);
            w.render_into(k, &[0, 1])
        })
    }

    fn met_by_a_token() {
        type Call = fn(&World) -> Result<(), Error>;
        let calls: [(&str, Call); 2] = [
            ("try_wait", |w| w.tokens[0].try_wait()),
            ("try_pixels", |w| w.tokens[0].try_pixels().map(drop)),
        ];
        for (what, call) in calls {
            let w = unseen(what);
            let start = tally();
            assert_eq!(call(&w), Err(Error::GpuFailed), "{what}");
            let counted = tally().since(start);
            assert_eq!((counted.waits, counted.bytes_read), (1, 0), "{what}");
            w.end();
        }

        let w = unseen_image("ImageRender::try_wait");
        assert_eq!(w.renders[0].try_wait(), Err(Error::GpuFailed));
        w.end();

        // The ones that poll: false, or completed as it was, all along.
        type Poll = fn(&World);
        let polls: [(&str, bool, Poll); 3] = [
            ("InPlace::is_complete", false, |w| {
                assert!(!w.tokens[0].is_complete(), "a lost render complete");
            }),
            ("ImageRender::is_complete", true, |w| {
                assert!(!w.renders[0].is_complete(), "a lost render complete");
            }),
            ("completed", false, |w| {
                assert_eq!(w.r.completed(), TimelineValue::ZERO);
            }),
        ];
        for (what, image, poll) in polls {
            let w = if image {
                unseen_image(what)
            } else {
                unseen(what)
            };
            let start = Instant::now();
            while w.r.failure().is_none() {
                assert!(start.elapsed() < Duration::from_secs(60), "{what}: never");
                poll(&w);
                std::thread::sleep(Duration::from_millis(1));
            }
            poll(&w);
            w.end();
        }
    }

    fn a_later_writer_lost() {
        let what = "a token whose target a lost render wrote";
        let mut w = World::new(what, fresh(Stages::All));
        w.add(&squares(3)).expect("queued");
        w.draw(&[0], None).expect("not waited for");
        assert_eq!(w.tokens[0].try_wait(), Ok(()));
        w.r.fail_commit(1);
        // The later render's failure reaches the earlier token's pixels,
        // whether or not its own call saw it end.
        let _ = w.draw(&[1, 2], None);
        let start = tally();
        assert_eq!(w.tokens[0].try_pixels(), Err(Error::GpuFailed), "{what}");
        assert_eq!(tally().since(start).bytes_read, 0, "{what}: read");
        assert_eq!(w.r.failure().expect("latched").value, Some(tv(2)));
        assert!(!w.r.is_lost(tv(1)) && w.r.is_lost(tv(2)), "{what}");
        w.end();
    }

    fn an_open_pass() {
        repeated("a pass opened behind a long frame", |what| {
            let mut w = World::new(what, fresh(Stages::All));
            let k = w
                .create(desc(16, 16, ImageKind::Color))
                .expect("an image is made");
            let image = w.images[k].metal;
            w.long().expect("nothing fails yet");
            w.r.fail_commit(1);
            w.long().expect("not waited for");
            let token = w.tokens.pop().expect("drawn");
            // Opening it polls, and finds the first long frame running, or
            // else may see the failure already.
            let value = match w.r.image_pass(&[image], &[]) {
                Ok(pass) => {
                    assert_eq!(token.try_wait(), Err(Error::GpuFailed), "{what}");
                    let start = tally();
                    let value = pass.commit();
                    let counted = tally().since(start);
                    assert_eq!(counted.waits, 0, "{what}: its commit waited");
                    Some(value)
                }
                Err(e) => {
                    assert_eq!(e, Error::GpuFailed, "{what}");
                    None
                }
            };
            if let Some(value) = value {
                assert_eq!(value, token.value().next(), "{what}: its value");
                assert!(w.r.is_lost(value), "{what}: its value is not lost");
                let failed = w.r.failure().expect("latched").value;
                assert_eq!(failed, Some(token.value()), "{what}: replaced");
            }
            w.tokens.push(token);
            w.end();
            value.is_some()
        });
    }

    fn wrappers_panic() {
        type Call = fn(&mut World);
        let calls: [(&str, bool, Call); 5] = [
            ("wait_until", false, |w| w.r.wait_until(tv(1))),
            ("flush", false, |w| w.r.flush()),
            ("InPlace::wait", false, |w| w.tokens[0].wait()),
            ("InPlace::pixels", false, |w| drop(w.tokens[0].pixels())),
            ("ImageRender::wait", true, |w| w.renders[0].wait()),
        ];
        for (what, image, call) in calls {
            let mut w = if image {
                unseen_image(what)
            } else {
                unseen(what)
            };
            assert_eq!(w.r.failure(), None, "{what}: before it");
            assert_wrapper(what, || call(&mut w));
            w.end();
        }
        // It never polls, so it can only find the failure latched.
        let what = "in_place_buffer";
        let w = unseen(what);
        until_latched(what, &w.r);
        assert_wrapper(what, || _ = w.r.in_place_buffer(&w.tokens[0]));
        w.end();
    }

    // ------------------------------------------------------ drops

    fn drops_after_a_failure() {
        // Unseen: the drop itself has nothing to read, and the token meets
        // the failure after it.
        let World { r, tokens, .. } = unseen("dropped unseen");
        drop(r);
        assert_eq!(tokens[0].try_pixels(), Err(Error::GpuFailed));
        assert!(!tokens[0].is_complete());
        assert_wrapper("a token of a renderer dropped", || tokens[0].wait());

        // Latched, on a thread that is panicking: its panic is the one
        // that comes out.
        for latched in [false, true] {
            let what = format!("dropped while panicking, latched {latched}");
            let World { r, tokens, .. } = unseen(&what);
            if latched {
                until_latched(&what, &r);
            }
            let text = panic_text(&what, move || {
                let _held = r;
                panic!("an outer panic");
            });
            assert_eq!(text, "an outer panic", "{what}");
            assert_eq!(tokens[0].try_wait(), Err(Error::GpuFailed), "{what}");
        }

        // With fills queued.
        let mut w = unseen("dropped with fills queued");
        w.add(&squares(4)).expect("queued");
        until_latched("dropped with fills queued", &w.r);
        assert!(w.r.queued_fills() > 0, "nothing queued");
        w.end();
    }

    /// A renderer whose one flat chain writes an overflow word, its rows
    /// unread: a circle of more pieces than the forced reserve of 16, whose
    /// kernels keep to the reserve and say so. Flushed and not waited for.
    fn overflowed(fail: bool) -> MetalRenderer {
        let mut r = fresh(Stages::All);
        overflow(&mut r, fail);
        r
    }

    fn overflow(r: &mut MetalRenderer, fail: bool) {
        let points = (0..256)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 256.0;
                [
                    (3000.0 * a.cos()).round() as i32,
                    (3000.0 * a.sin()).round() as i32,
                ]
            })
            .collect();
        r.force_flat_reserve(16, u32::MAX);
        let id = r
            .upload_flat(&flat_of(points, vec![256]))
            .expect("a valid path");
        let placed = Placed {
            a: UNIT.a,
            c: [1000 << K, 1000 << K],
        };
        r.rasterize_placed(id, &placed).expect("queued");
        if fail {
            r.fail_commit(1);
        }
        r.flush_no_wait();
    }

    fn drops_with_flat_rows_unread() {
        let r = overflowed(false);
        let text = panic_text("the control", move || drop(r));
        assert!(text.contains(OVERFLOW_TEXT), "the control: {text:?}");

        let start = tally();
        drop(overflowed(true));
        assert_eq!(tally().since(start).bytes_read, 0, "unseen: read");

        let r = overflowed(true);
        until_latched("flat rows unread", &r);
        assert_eq!(r.bound_overflows(), 0, "read by a poll");
        let start = tally();
        drop(r);
        assert_eq!(tally().since(start), Tally::default(), "latched");

        for latched in [false, true] {
            let what = format!("flat rows unread, panicking, latched {latched}");
            let r = overflowed(true);
            if latched {
                until_latched(&what, &r);
            }
            let text = panic_text(&what, move || {
                let _held = r;
                panic!("an outer panic");
            });
            assert_eq!(text, "an outer panic", "{what}");
        }
    }

    // ------------------------------------------------------ good frames

    /// Every kind of call, each frame waited for so that every count is
    /// fixed by the calls, and what was counted after each frame.
    fn counted(w: &mut World) -> Vec<(FrameLog, FlushLog, PoolLog, Tally)> {
        let mut seen = Vec::new();
        let mut start = tally();
        let mut note = |w: &World| {
            let logs = (w.r.frame_log(), w.r.flush_log(), w.r.pool_log());
            seen.push((logs.0, logs.1, logs.2, tally().since(start)));
            start = tally();
        };
        let mut script = || -> Result<(), Error> {
            let a = w.add(&tall(6))?;
            w.show(&w.all(), None)?;
            note(w);
            w.add(&squares(3))?;
            w.flush()?;
            w.value(a)?;
            w.render(&w.all(), None)?;
            note(w);
            w.release(a..a + 5)?;
            w.add(&squares(3))?;
            w.render(&w.all(), None)?;
            note(w);
            for _ in 0..6 {
                w.show(&w.all(), None)?;
                note(w);
            }
            Ok(())
        };
        script().expect("nothing fails");
        seen
    }

    fn good_frames() {
        let mut plain = World::new("never armed", fresh(Stages::All));
        let want = counted(&mut plain);
        let mut armed = World::new("armed past the end", fresh(Stages::All));
        armed.r.fail_commit(1000);
        assert_eq!(counted(&mut armed), want, "armed");
        let mut back = World::new("taken back", fresh(Stages::All));
        back.r.fail_commit(1);
        back.r.fail_commit(0);
        assert_eq!(counted(&mut back), want, "taken back");

        // A steady frame in place, by the frame log's own description.
        let (steady, ..) = want.last().expect("frames");
        assert_eq!(steady.command_buffers, 1, "{steady:?}");
        assert_eq!(steady.buffers_created, 0, "{steady:?}");
        assert_eq!(steady.waits, 0, "{steady:?}");
        assert_eq!(steady.bytes_read_back, 4, "{steady:?}");

        // A second request replaces the first.
        let mut replaced = World::new("replaced", fresh(Stages::All));
        replaced.r.fail_commit(1);
        replaced.r.fail_commit(2);
        replaced.add(&squares(2)).expect("queued");
        replaced
            .render(&[0], None)
            .expect("the first does not fail");
        let second = replaced.render(&[1], None);
        assert_eq!(second, Err(Error::GpuFailed), "the second");
        replaced.end();

        // The queries.
        let w = &mut plain;
        let all = w.all();
        w.draw(&all, None).expect("draws");
        let token = w.tokens.last().expect("drawn");
        let raster = w.held[all[0]].expect("held").0;
        let start = tally();
        assert_eq!(w.r.failure(), None);
        assert!(!w.r.is_lost(token.value()));
        assert!(!w.r.is_lost(token.value().next()), "not issued");
        assert!(w.r.ready_at(raster).is_ok());
        assert!(w.r.try_in_place_buffer(token).is_ok());
        let _ = (w.r.completed(), token.is_complete());
        assert_eq!(tally().since(start), Tally::default(), "a query counted");
        assert_eq!(w.r.try_wait_until(token.value()), Ok(()));
        let counted = tally().since(start);
        let one = Tally {
            waits: 1,
            ..Tally::default()
        };
        assert_eq!(counted, one, "try_wait_until");
        assert!(token.is_complete());
    }

    fn reported_once_finished() {
        let mut running = 0;
        for rep in 0..REPS {
            let what = format!("reported once finished, repetition {rep}");
            let mut w = World::new(&what, fresh(Stages::All));
            w.long().expect("nothing fails yet");
            w.r.fail_commit(1);
            w.long().expect("not waited for");
            let v = w.tokens[1].value();
            let _ = w.r.completed();
            if w.r.failure().is_none() {
                running += 1;
                assert!(!w.r.is_lost(v), "{what}: lost while it runs");
                assert!(w.r.try_in_place_buffer(&w.tokens[1]).is_ok(), "{what}");
            }
            assert_eq!(w.tokens[1].try_wait(), Err(Error::GpuFailed), "{what}");
            assert_eq!(w.r.failure().expect("latched").value, Some(v), "{what}");
            w.end();
            if running > 0 {
                return;
            }
        }
        panic!("the long frame was never seen running");
    }

    // ------------------------------------------------------ the recovery

    /// Fills that keep a renderer's memory in use before a failure, and
    /// fills whose rasters are empty in part or in full.
    fn odd_fills() -> Vec<PreparedFill> {
        let apart = [rect(0, 0, 6, 4), rect(2, 40, 9, 44)].concat();
        vec![
            fill(Vec::new(), FillRule::NonZero),
            triangle(),
            fill(apart, FillRule::NonZero),
            fill(rect(3, 3, 3, 9), FillRule::NonZero),
            fill(rect(1, 5, 9, 5), FillRule::EvenOdd),
            squares(1).remove(0),
            tall(1).remove(0),
            fill(Vec::new(), FillRule::EvenOdd),
        ]
    }

    /// Fails the next command buffer, a flush's, and recovers.
    fn fail_a_flush(w: &mut World) {
        w.add(&squares(2)).expect("queued");
        w.r.fail_commit(1);
        assert_eq!(w.flush(), Err(Error::GpuFailed), "{}", w.what);
        w.refused();
        w.recover(false);
    }

    fn nothing_latched() {
        let mut w = World::new("nothing latched", fresh(Stages::All));
        w.r.lose_at_recovery(true);
        assert_eq!(w.r.recover(), Ok(()), "a new renderer");
        w.add(&squares(3)).expect("queued");
        let cover = w.add(&[cover_fill()]).expect("queued");
        let image = w
            .create(desc(16, 16, ImageKind::Color))
            .expect("an image is made");
        w.write(image, 5).expect("written");
        let flat = w.upload(&flat_square()).expect("uploaded");
        w.draw(&[0, 1], None).expect("draws");
        w.add(&squares(1)).expect("queued");
        let queued = w.r.queued_fills();

        let start = tally();
        assert_eq!(w.r.recover(), Ok(()), "work in flight");
        assert_eq!(tally().since(start), Tally::default(), "counted");
        assert_eq!(w.r.queued_fills(), queued, "the queue");
        assert!(!w.r.is_lost(w.tokens[0].value()));
        assert_eq!(w.tokens[0].try_wait(), Ok(()));
        w.show(&[0, 1, 2], Some((cover, image))).expect("draws");
        w.place(flat, 3).expect("the path is held");
        w.render(&w.all(), None).expect("draws");
        assert_eq!(w.r.recover(), Ok(()), "work complete");
        w.render(&w.all(), None).expect("draws");
        w.finish();

        // It asks what is latched and polls nothing.
        let mut w = unseen("a failure not seen yet");
        w.r.lose_at_recovery(true);
        let_it_end();
        assert_eq!(w.r.recover(), Ok(()));
        assert_eq!(w.r.failure(), None, "seen by it");
        let raster = w.held[0].expect("held").0;
        assert!(w.r.bytes(raster).is_ok(), "released");
        until_latched(&w.what, &w.r);
        w.refused();
        w.recover(false);
        assert_eq!(afterwards(&mut w), Ok(()));
        w.finish();
    }

    fn a_surviving_token() {
        for lose in [false, true] {
            let what = format!("a surviving token, overwritten {lose}");
            let mut w = World::new(&what, fresh(Stages::All));
            w.lose = lose;
            w.add(&squares(4)).expect("queued");
            let small = SurfaceSize::new(64, 48);
            let (older, older_want) = w.token(small, &[0, 1]).expect("draws");
            assert_eq!(older.try_wait(), Ok(()));
            let k = w
                .create(desc(16, 16, ImageKind::Color))
                .expect("an image is made");
            w.render_into(k, &[0]).expect("draws");
            let into = w.renders.pop().expect("rendered into");
            // Complete, its error word not read.
            let (current, current_want) = w.token(SIZE, &[1, 2, 3]).expect("draws");
            let start = Instant::now();
            while !current.is_complete() {
                assert!(start.elapsed() < Duration::from_secs(60), "{what}");
                std::thread::sleep(Duration::from_millis(1));
            }

            for round in 0..2 {
                w.add(&squares(2)).expect("queued");
                w.r.fail_commit(1);
                assert_eq!(w.flush(), Err(Error::GpuFailed), "{what}");
                for t in [&older, &current] {
                    assert!(t.is_complete(), "{what}: while failed");
                    assert_eq!(t.try_wait(), Err(Error::GpuFailed), "{what}");
                    assert_eq!(t.try_pixels(), Err(Error::GpuFailed), "{what}");
                }
                assert!(into.is_complete());
                assert_eq!(into.try_wait(), Err(Error::GpuFailed), "{what}");
                w.refused();
                w.recover(false);

                for drawn in [false, true] {
                    let what = format!("{what}, round {round}, drawn {drawn}");
                    if drawn {
                        assert_eq!(afterwards(&mut w), Ok(()), "{what}");
                    }
                    for t in [&older, &current] {
                        assert!(t.is_complete() && !w.r.is_lost(t.value()), "{what}");
                        assert_eq!(t.try_wait(), Ok(()), "{what}");
                        t.wait();
                        assert!(w.r.try_in_place_buffer(t).is_ok(), "{what}");
                    }
                    assert!(into.is_complete(), "{what}");
                    assert_eq!(into.try_wait(), Ok(()), "{what}");
                    into.wait();
                    // The older one's target was no longer the renderer's.
                    assert!(older.pixels() == older_want, "{what}: the older");
                    let kept = current.pixels() == current_want;
                    assert_eq!(kept, !lose, "{what}: the renderer's target");
                }
            }
            w.finish();
            assert!(older.pixels() == older_want, "{what}: after the drop");
        }
    }

    fn an_older_token_of_a_lost_target() {
        for stages in [Stages::Composite, Stages::Sort, Stages::All] {
            let what = format!("an older token, {stages:?}");
            let banded = stages != Stages::All;
            let r = if banded {
                banded_world(stages)
            } else {
                fresh(stages)
            };
            let mut w = World::new(&what, r);
            w.lose = false;
            w.add(&squares(24)).expect("queued");
            let all = w.all();
            let small = SurfaceSize::new(64, 48);
            let (other, other_want) = w.token(small, &[0]).expect("draws");
            let (older, _) = w.token(SIZE, &all).expect("draws");
            assert_eq!(other.try_wait(), Ok(()));
            assert_eq!(older.try_wait(), Ok(()));
            // A render without a damaged tile: a token of the same target.
            let empty = Frame::new(SIZE, BACKGROUND);
            let idle = w.r.render_in_place(&empty, TILE, &[]).expect("nothing");
            assert_eq!(idle.try_wait(), Ok(()));

            w.r.fail_commit(1);
            let [f, _] = w.frames(SIZE, &all, None);
            let lost = w.r.render_in_place(&f, TILE, &f.damage);
            if banded {
                // The band's own commit was waited for within the call.
                assert_eq!(lost.err(), Some(Error::GpuFailed), "{what}");
                let value = w.r.failure().expect("latched").value;
                assert_eq!(value, None, "{what}: not a band's");
            } else {
                drop(lost);
                until_latched(&what, &w.r);
            }
            w.refused();
            w.recover(false);
            for drawn in [false, true] {
                let what = format!("{what}, drawn {drawn}");
                if drawn {
                    assert_eq!(plain(&mut w), Ok(()), "{what}");
                }
                assert!(older.is_complete(), "{what}: its render completed");
                token_lost(&what, &w.r, &older);
                token_lost(&format!("{what}, no damage"), &w.r, &idle);
                assert_eq!(other.try_wait(), Ok(()), "{what}: another target's");
                assert!(other.pixels() == other_want, "{what}: another target's");
            }
            w.finish();
        }
    }

    fn the_callers_target() {
        for in_place in [false, true] {
            let what = format!("the caller's target, then in place {in_place}");
            let mut w = World::new(&what, fresh(Stages::All));
            w.add(&squares(4)).expect("queued");
            let mut mine = Target::from_bytes(SIZE, pattern(SIZE));
            let [f, _] = w.frames(SIZE, &[0, 1], None);
            assert_eq!(w.r.render(&f, TILE, &mut mine), Ok(()));
            let good = mine.as_bytes().to_vec();

            w.r.fail_commit(1);
            let [f, _] = w.frames(SIZE, &[2, 3], None);
            let failed = w.r.render(&f, TILE, &mut mine);
            assert_eq!(failed, Err(Error::GpuFailed), "{what}");
            assert!(mine.as_bytes() == good, "{what}: written at the failure");
            w.refused();
            w.recover(false);
            assert!(mine.as_bytes() == good, "{what}: written at the recovery");

            // The first frame after it damages a part.
            w.add(&squares(4)).expect("queued");
            let [mut f, mut cpu_f] = w.frames(SIZE, &[0, 1, 2, 3], None);
            let part = Rect::new(8, 0, 24, 20);
            f.damage = vec![part];
            cpu_f.damage = vec![part];
            let (got, mut want) = if in_place {
                let token = w.r.render_in_place(&f, TILE, &f.damage).expect("draws");
                let got = Target::from_bytes(SIZE, token.pixels());
                (got, Target::new(SIZE))
            } else {
                assert_eq!(w.r.render(&f, TILE, &mut mine), Ok(()), "{what}");
                (mine, Target::from_bytes(SIZE, good.clone()))
            };
            w.cpu.render(&cpu_f, TILE, &mut want).expect("cpu");
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{what}: {cmp}");
            assert_eq!(afterwards(&mut w), Ok(()), "{what}");
            w.finish();
        }
    }

    /// Of `n`-th calls' counts, what does not depend on the buffers a
    /// renderer has, and the buffers created.
    fn without_buffers(
        w: &World,
        counts: &[(FrameLog, FlushLog, PoolLog, Tally)],
    ) -> Vec<((FrameLog, FlushLog, PoolLog, Tally), u32)> {
        counts
            .iter()
            .map(|&(mut frame, mut flush, mut pool, tally)| {
                let created = frame.buffers_created + flush.buffers_created;
                frame.buffers_created = 0;
                flush.buffers_created = 0;
                pool.grows -= w.base.0.grows;
                pool.compactions -= w.base.0.compactions;
                ((frame, flush, pool, tally), created)
            })
            .collect()
    }

    fn counters_after_a_recovery() {
        let mut new = World::new("a new renderer", fresh(Stages::All));
        let want = counted(&mut new);
        for before in [
            "nothing",
            "a flush",
            "frames",
            "a flush not waited for",
            "a compaction due",
            "fills queued",
        ] {
            let what = format!("recovered after {before}");
            let mut w = World::new(&what, fresh(Stages::All));
            match before {
                "nothing" => {
                    // The first command buffer, a render's.
                    w.add(&squares(2)).expect("queued");
                    w.r.fail_commit(1);
                    assert_eq!(w.render(&[0], None), Err(Error::GpuFailed), "{what}");
                }
                "a flush" => {}
                "frames" => {
                    counted(&mut w);
                    w.draw(&w.all(), None).expect("draws");
                }
                "a flush not waited for" => {
                    w.add(&squares(2)).expect("queued");
                    w.r.fail_commit(1);
                    let _ = w.flush_unwaited();
                    until_latched(&what, &w.r);
                }
                "a compaction due" => compaction_due(&mut w),
                _ => fail_with_fills_queued(&mut w),
            }
            if w.r.failure().is_none() {
                fail_a_flush(&mut w);
            } else {
                w.refused();
                w.recover(false);
            }
            let got = counted(&mut w);
            assert_eq!(got.len(), want.len());
            let pairs = without_buffers(&w, &got)
                .into_iter()
                .zip(without_buffers(&new, &want));
            for (k, ((got, made), (want, made_new))) in pairs.enumerate() {
                assert_eq!(got, want, "{what}: call {k}");
                assert!(made <= made_new, "{what}: call {k} made {made}");
            }
            assert_eq!(got.last().map(|c| c.0), want.last().map(|c| c.0));
            w.finish();
        }
    }

    /// Fails a renderer that has a compaction due: ten rasters learned,
    /// nine released, no flush since.
    fn compaction_due(w: &mut World) {
        let a = w.add(&tall(10)).expect("queued");
        w.render(&w.all(), None).expect("draws");
        w.value(a).expect("learned");
        w.r.fail_commit(1);
        let _ = w.draw(&[a + 9], None);
        until_latched(&w.what, &w.r);
        for k in a..a + 9 {
            let (id, _) = w.held[k].take().expect("held");
            assert_eq!(w.r.release(id), Ok(()), "{}", w.what);
        }
    }

    /// Fails a renderer that has fills queued, of both kinds: the pass that
    /// fails flushes nothing.
    fn fail_with_fills_queued(w: &mut World) {
        let k = w
            .create(desc(4, 4, ImageKind::Color))
            .expect("an image is made");
        let flat = w.upload(&flat_square()).expect("uploaded");
        w.add(&squares(3)).expect("queued");
        w.place(flat, 1).expect("queued");
        assert_eq!(w.r.queued_fills(), 4, "{}", w.what);
        w.r.fail_commit(1);
        w.pass(k, k).expect("its commit polls nothing");
        until_latched(&w.what, &w.r);
        assert_eq!(w.r.queued_fills(), 4, "{}: flushed", w.what);
    }

    fn decisions_after_a_recovery() {
        // Early flushes: the open chain is empty again.
        let mut new = World::new("a new renderer", early_world());
        let mut w = World::new("early flushes after a recovery", early_world());
        w.r.set_early(false);
        fail_with_fills_queued(&mut w);
        w.refused();
        w.recover(false);
        w.r.set_early(true);
        let logs = [&mut new, &mut w].map(|w| {
            w.add(&squares(6)).expect("queued");
            w.render(&w.all(), None).expect("draws");
            let mut log = w.r.flush_log();
            log.buffers_created = 0;
            log
        });
        assert_eq!(logs[0].early, 1, "the control: {:?}", logs[0]);
        assert_eq!(logs[0], logs[1], "early flushes");
        w.finish();

        // Compactions: due when the holes exceed what is live; of the
        // recovered, one had much released and one had much live.
        let new = World::new("a new renderer", fresh(Stages::All));
        let mut holes = World::new("compactions, holes before", fresh(Stages::All));
        compaction_due(&mut holes);
        holes.refused();
        holes.recover(false);
        let mut live = World::new("compactions, all live before", fresh(Stages::All));
        let a = live.add(&tall(20)).expect("queued");
        live.render(&live.all(), None).expect("draws");
        live.value(a).expect("learned");
        fail_a_flush(&mut live);
        for mut w in [new, holes, live] {
            // Nothing is queued or due: nothing is committed.
            let completed = w.r.completed();
            w.flush().expect("nothing fails");
            assert_eq!(w.r.completed(), completed, "{}: a flush", w.what);
            let a = w.add(&tall(6)).expect("queued");
            w.render(&w.all(), None).expect("draws");
            w.value(a).expect("learned");
            for (released, compactions) in [(a..a + 1, 0), (a + 1..a + 5, 1)] {
                w.release(released).expect("nothing fails");
                w.add(&squares(1)).expect("queued");
                w.render(&w.all(), None).expect("draws");
                assert_eq!(w.compactions(), compactions, "{}", w.what);
            }
            w.finish();
        }

        // Waits: a flush waits for itself alone.
        let mut w = World::new("a flush's wait after a recovery", fresh(Stages::All));
        w.add(&squares(2)).expect("queued");
        w.r.fail_commit(1);
        let _ = w.flush_unwaited();
        until_latched(&w.what, &w.r);
        w.refused();
        w.recover(false);
        w.add(&squares(2)).expect("queued");
        let start = tally();
        w.flush().expect("nothing fails");
        assert_eq!(tally().since(start).waits, 1, "{}", w.what);
        w.finish();

        // Growths: what fitted before fits again.
        let mut w = World::new("growths after a recovery", small_pool(Stages::All));
        growth(&mut w).expect("nothing fails yet");
        fail_a_flush(&mut w);
        growth(&mut w).expect("nothing fails");
        assert_eq!(w.grows(), 0, "{}", w.what);
        w.finish();
    }

    /// A script for the probe: two renders in place, a flush apart, a
    /// waited render with a flush in it.
    fn probed(w: &mut World) -> Result<(), Error> {
        w.add(&squares(3))?;
        w.show(&w.all(), None)?;
        w.show(&w.all(), None)?;
        w.add(&squares(2))?;
        w.flush()?;
        w.add(&squares(2))?;
        w.render(&w.all(), None)
    }

    fn the_probe_after_a_recovery() {
        let mut new = World::new("a new renderer", fresh(Stages::All));
        new.r.set_probe(false).expect("a probe");
        probed(&mut new).expect("nothing fails");
        let want = new.r.take_render_times();
        let want_flushes = new.r.take_flush_times();
        assert_eq!((want.len(), want_flushes.len()), (3, 1), "the control");

        for taken in [false, true] {
            let what = format!("probed, taken before the failure {taken}");
            let mut w = World::new(&what, fresh(Stages::All));
            w.r.set_probe(false).expect("a probe");
            probed(&mut w).expect("nothing fails yet");
            if taken {
                assert_eq!(w.r.take_render_times().len(), 3, "{what}");
                assert_eq!(w.r.take_flush_times().len(), 1, "{what}");
            }
            // Open entries: renders in place and a flush, the first failed.
            w.r.fail_commit(1);
            let _ = w.draw(&w.all(), None).and_then(|()| {
                w.add(&squares(1))?;
                w.flush_unwaited()?;
                w.draw(&w.all(), None)
            });
            until_latched(&what, &w.r);
            w.refused();
            w.recover(false);

            let kept = w.r.take_render_times();
            let most = if taken { 0 } else { 3 };
            assert!(kept.len() <= most, "{what}: {} kept", kept.len());
            for (k, (got, want)) in kept.iter().zip(&want).enumerate() {
                assert_eq!((got.keys, got.in_place), (want.keys, want.in_place));
                assert!(got.gpu_end >= got.gpu_start, "{what}: entry {k}");
            }
            let flushes = w.r.take_flush_times();
            assert_eq!(flushes.len(), usize::from(!taken), "{what}");

            let before = w.r.completed();
            probed(&mut w).expect("nothing fails");
            let got = w.r.take_render_times();
            assert_eq!(got.len(), 3, "{what}: renders after it");
            for (got, want) in got.iter().zip(&want) {
                assert_eq!((got.keys, got.in_place), (want.keys, want.in_place));
            }
            let got = w.r.take_flush_times();
            assert_eq!(got.len(), 1, "{what}: flushes after it");
            assert!(got[0].value > before && !got[0].early, "{what}");
            w.finish();
        }
    }

    /// The text of every wrapper's panic while failed.
    fn assert_texts(w: &mut World, text: &str) {
        let what = w.what.clone();
        let t = w.tokens.last().expect("a token");
        assert_eq!(panic_text(&what, || t.wait()), text);
        assert_eq!(panic_text(&what, || drop(t.pixels())), text);
        assert_eq!(panic_text(&what, || _ = w.r.in_place_buffer(t)), text);
        assert_eq!(panic_text(&what, || w.r.wait_until(tv(0))), text);
        assert_eq!(panic_text(&what, || w.r.flush()), text);
    }

    fn panic_texts() {
        repeated("both texts", |what| {
            // `completed()` meets the first, a poll.
            let mut w = unseen(&format!("{what}, a poll"));
            until_latched(what, &w.r);
            let error = w.r.failure().expect("latched").error;
            assert!(error.contains(HOOK_TEXT), "{what}: {error}");
            assert_texts(&mut w, &format!("{POLL_MET}{error}"));
            w.refused();
            w.recover(false);
            w.r.flush();

            // A wait meets the second, if the long frames still run.
            w.what = format!("{what}, a wait");
            w.long().expect("nothing fails yet");
            w.r.fail_commit(1);
            w.long().expect("not waited for");
            let token = w.tokens.pop().expect("drawn");
            let text = panic_text(what, || token.wait());
            w.tokens.push(token);
            let error = w.r.failure().expect("latched").error;
            let waited = text == format!("{WAIT_MET}{error}");
            assert!(waited || text == format!("{POLL_MET}{error}"), "{text}");
            assert_texts(&mut w, &text);
            // Its lost tokens' texts are the recovery's checks.
            w.refused();
            w.recover(false);
            w.finish();
            waited
        });
    }

    fn dirty_memory() {
        // The raster pool, its spare buffers and the arena.
        let mut w = World::new("dirty rasters", fresh(Stages::All));
        w.add(&[tall(40), squares(40)].concat()).expect("queued");
        w.render(&w.all(), None).expect("draws");
        w.release(0..60).expect("nothing fails yet");
        w.add(&squares(3)).expect("queued");
        w.render(&w.all(), None).expect("draws");
        assert_eq!(w.compactions(), 1, "no spare buffers");
        let ring: Vec<[i32; 2]> = (0..64)
            .map(|k| [320 * (k % 8), 40 * k + 320 * (k % 2)])
            .collect();
        let flat = w.upload(&flat_of(ring, vec![64])).expect("uploaded");
        w.place(flat, 1).expect("queued");
        w.render(&w.all(), None).expect("draws");
        fail_a_flush(&mut w);

        let mut new = World::new("a new renderer", fresh(Stages::All));
        for w in [&mut w, &mut new] {
            let first = w.add(&odd_fills()).expect("queued");
            w.flush().expect("nothing fails");
            for k in first..first + odd_fills().len() {
                w.value(k).expect("nothing fails");
            }
        }
        let (got, want) = (w.r.pool(), new.r.pool());
        assert_eq!(got.state, want.state, "the pool's ends");
        assert_eq!(got.headers, want.headers, "headers");
        assert!(got.entries == want.entries, "entries");
        assert!(got.row_starts == want.row_starts, "row words");
        for w in [&mut w, &mut new] {
            let flat = w.upload(&flat_square()).expect("uploaded");
            let k = w.place(flat, 2).expect("queued");
            w.value(k).expect("nothing fails");
            w.show(&w.all(), None).expect("draws");
            w.render(&w.all(), None).expect("draws");
        }
        // A compaction into the spare buffers.
        w.add(&tall(30)).expect("queued");
        w.render(&w.all(), None).expect("draws");
        let last = w.held.len();
        w.release(last - 28..last).expect("nothing fails");
        w.add(&odd_fills()).expect("queued");
        w.render(&w.all(), None).expect("draws");
        assert_eq!(w.compactions(), 1, "no compaction after it");
        for k in w.all() {
            w.value(k).expect("nothing fails");
        }
        w.finish();

        dirty_images();
    }

    fn dirty_images() {
        const RED: Color = Color::new(200, 0, 0, 255);
        for pending in [false, true] {
            let what = format!("dirty images, a growth's copy pending {pending}");
            let mut w = World::new(&what, image_world());
            let cover = w.add(&[cover_fill()]).expect("queued");
            let square = desc(16, 16, ImageKind::Color);
            let a = w.create(square).expect("an image is made");
            w.write(a, 9).expect("written");
            w.paint(cover, a, Color::WHITE).expect("draws");
            if pending {
                let b = w.create(square).expect("an image is made");
                w.write(b, 77).expect("written");
                let log = w.r.image_log();
                assert_eq!((log.grows, log.copy_dispatches), (1, 0), "{what}");
            }
            fail_a_flush(&mut w);

            let cover = w.add(&[cover_fill()]).expect("queued");
            let odd = desc(7, 5, ImageKind::Coverage);
            let kinds = [desc(5, 3, ImageKind::Color), odd, odd];
            let made: Vec<usize> = kinds
                .iter()
                .map(|&d| w.create(d).expect("an image is made"))
                .collect();
            for &k in &made {
                w.paint(cover, k, RED).expect("draws");
            }
            let copies = w.r.image_log().copy_dispatches;
            assert_eq!(copies, 0, "{what}: the old pool copied");
            // A part of a coverage image, no word of it whole.
            let part = TexelRect::new(4, 1, 7, 3);
            let i = &w.images[made[2]];
            let (id, cpu_id) = (i.metal, i.cpu);
            assert_eq!(w.r.write_image(id, part, &[210; 6]), Ok(()), "{what}");
            w.cpu.write_image(cpu_id, part, &[210; 6]).expect("cpu");
            w.paint(cover, made[2], RED).expect("draws");

            // More than the pool holds: a growth whose copy is pending,
            // with zeros staged for what is new.
            let grows = w.r.image_log().grows;
            let large = w
                .create(desc(40, 40, ImageKind::Color))
                .expect("an image is made");
            assert_eq!(w.r.image_log().grows, grows + 1, "{what}: no growth");
            for k in [large, made[2], made[0], made[1]] {
                w.paint(cover, k, RED).expect("draws");
            }
            w.write(large, 31).expect("written");
            w.paint(cover, large, Color::WHITE).expect("draws");
            w.finish();
        }
    }

    fn behind_a_long_frame() {
        repeated("a recovery behind a long frame", |what| {
            let mut w = World::new(what, fresh(Stages::All));
            w.lose = false;
            w.long().expect("nothing fails yet");
            assert_eq!(w.tokens[0].try_wait(), Ok(()), "{what}");
            // One runs while the failing flush and the other are committed.
            w.long().expect("nothing fails yet");
            w.add(&squares(1)).expect("queued");
            w.r.fail_commit(1);
            let issued = w.flush_unwaited().and_then(|()| w.long()).is_ok();
            until_latched(what, &w.r);
            let took = w.recover(false);
            assert!(took < Duration::from_secs(3), "{what}: took {took:?}");
            assert_eq!(afterwards(&mut w), Ok(()), "{what}");
            w.finish();
            // One sleep at least: the long frame was running.
            issued && took >= Duration::from_millis(1)
        });
    }

    fn drops_after_a_recovery() {
        for lose in [false, true] {
            let what = format!("flat rows unread at a recovery, overwritten {lose}");
            let mut r = overflowed(true);
            until_latched(&what, &r);
            r.lose_at_recovery(lose);
            assert_eq!(r.recover(), Ok(()), "{what}");
            assert_eq!(r.bound_overflows(), 0, "{what}: read by the recovery");
            let start = tally();
            drop(r);
            assert_eq!(tally().since(start), Tally::default(), "{what}: the drop");
        }

        // An overflow after a recovery is reported as ever.
        let mut r = overflowed(true);
        until_latched("an overflow after a recovery", &r);
        assert_eq!(r.recover(), Ok(()));
        overflow(&mut r, false);
        let text = panic_text("an overflow after a recovery", move || drop(r));
        assert!(text.contains(OVERFLOW_TEXT), "{text:?}");

        // Error words unread, overwritten: neither the drop nor the frames
        // that take their slots read them.
        for drawn in [false, true] {
            let what = format!("error words unread at a recovery, drawn {drawn}");
            let mut w = World::new(&what, fresh(Stages::All));
            w.add(&squares(3)).expect("queued");
            w.draw(&[0, 1], None).expect("draws");
            w.r.fail_commit(1);
            let _ = w.draw(&[2], None);
            until_latched(&what, &w.r);
            w.refused();
            w.recover(false);
            if drawn {
                w.add(&squares(3)).expect("queued");
                for _ in 0..3 {
                    w.draw(&[0, 1, 2], None).expect("draws");
                }
            }
            w.finish();
        }
    }

    // ------------------------------- overflow words of prepared fills

    /// The two kinds of prepared fill whose overflow words the renderer
    /// keeps unread: a chain's, one row of a staging set, and those of a
    /// fill over the piece capacity, a buffer per chunk.
    const KINDS: [&str; 2] = ["a prepared chain", "a chunked fill"];

    /// Commits one flush, of value `at`, whose one fill is of `kind` and
    /// has more pieces than the keys it is made to reserve, so that its
    /// kernels keep to the reserve and set the overflow word. Not waited
    /// for. The reserve is taken back: later fills have theirs.
    fn overflow_prepared(r: &mut MetalRenderer, kind: &str, fail: bool) {
        let fills = if kind == KINDS[0] {
            r.force_chain_reserve(1);
            squares(1)
        } else {
            r.force_piece_capacity(64);
            r.force_fill_reserve(1);
            tall(1)
        };
        r.rasterize_all(&fills).expect("queued");
        if fail {
            r.fail_commit(1);
        }
        r.flush_no_wait();
        let log = r.flush_log();
        let chunked = u32::from(kind == KINDS[1]);
        assert_eq!((log.chains, log.chunked_fills), (1 - chunked, chunked));
        r.force_chain_reserve(u32::MAX);
        r.force_fill_reserve(u32::MAX);
    }

    fn overflowed_prepared(kind: &str, fail: bool) -> MetalRenderer {
        let mut r = fresh(Stages::All);
        overflow_prepared(&mut r, kind, fail);
        r
    }

    /// Drops `r`, whose last flush, of value `last`, overflowed without a
    /// failure: the drop reports it. It adds no wait for a prepared chain,
    /// so the flush is waited for first, which reads nothing.
    fn assert_reported(what: &str, r: MetalRenderer, last: TimelineValue) {
        r.wait_until(last);
        assert_eq!(r.bound_overflows(), 0, "{what}: read by the wait");
        let text = panic_text(what, move || drop(r));
        assert!(text.contains(PIECE_OVERFLOW_TEXT), "{what}: {text:?}");
    }

    fn drops_with_overflow_words_unread() {
        // Behind a long frame: the drop waits, once, for the chunked
        // fill's value, and reports. (For a chain it would not wait.)
        repeated("a chunked fill running at the drop", |what| {
            let mut w = World::new(what, fresh(Stages::All));
            w.long().expect("nothing fails");
            overflow_prepared(&mut w.r, KINDS[1], false);
            let World { r, .. } = w;
            let start = tally();
            let text = panic_text(what, move || drop(r));
            assert!(text.contains(PIECE_OVERFLOW_TEXT), "{what}: {text:?}");
            // No wait: its poll found the fill complete already.
            tally().since(start).waits == 1
        });

        for kind in KINDS {
            let control = overflowed_prepared(kind, false);
            assert_reported(&format!("{kind}, the control"), control, tv(1));

            // The drop is the first to look: it reads nothing, whether its
            // poll sees the failure or a command buffer still running.
            let r = overflowed_prepared(kind, true);
            let start = tally();
            drop(r);
            assert_eq!(tally().since(start).bytes_read, 0, "{kind}, unseen: read");

            let what = format!("{kind}, latched");
            let r = overflowed_prepared(kind, true);
            until_latched(&what, &r);
            assert_eq!(r.bound_overflows(), 0, "{what}: read by a poll");
            let start = tally();
            drop(r);
            assert_eq!(tally().since(start), Tally::default(), "{what}");

            for latched in [false, true] {
                let what = format!("{kind}, panicking, latched {latched}");
                let r = overflowed_prepared(kind, true);
                if latched {
                    until_latched(&what, &r);
                }
                let start = tally();
                let text = panic_text(&what, move || {
                    let _held = r;
                    panic!("an outer panic");
                });
                assert_eq!(text, "an outer panic", "{what}");
                assert_eq!(tally().since(start), Tally::default(), "{what}");
            }
        }
    }

    fn overflow_words_at_a_recovery() {
        for kind in KINDS {
            for lose in [false, true] {
                let what = format!("{kind} unread at a recovery, overwritten {lose}");
                let recovered = || {
                    let r = overflowed_prepared(kind, true);
                    until_latched(&what, &r);
                    let mut w = World::new(&what, r);
                    w.lose = lose;
                    w.refused();
                    w.recover(false);
                    // The lost value is completed: were the words kept,
                    // nothing would tell them from those of work that ran.
                    assert_eq!(w.r.completed(), tv(1), "{what}");
                    assert_eq!(w.r.bound_overflows(), 0, "{what}: read");
                    w
                };

                let World { r, .. } = recovered();
                let start = tally();
                drop(r);
                assert_eq!(tally().since(start), Tally::default(), "{what}: the drop");

                // Flushes, reads and renders poll and learn: none meets
                // the words of before.
                let mut w = recovered();
                assert_eq!(afterwards(&mut w), Ok(()), "{what}");
                assert_eq!(w.r.bound_overflows(), 0, "{what}: read afterwards");
                w.finish();

                let World { mut r, .. } = recovered();
                overflow_prepared(&mut r, kind, false);
                assert_reported(&format!("{what}, another after it"), r, tv(2));
            }
        }
    }
}
