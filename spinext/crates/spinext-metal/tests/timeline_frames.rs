// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step f1 of design/025 (Steps, row f1; sections 2 and 3), named `fs1`
//! here: a frame slot held by a frame of several renders, in the
//! timeline's model, `spinext_metal::model::timeline`, without the GPU.
//! The tests deliver the completions, so a wait is a fact of the model
//! and not of a GPU's speed.
//!
//! - By-hand cases with literal values worked from the design's text.
//! - Generated streams of frames given to two models, one that begins
//!   each frame and one that does not (a slot a render).
//! - Seeded runs of every operation, checked after each against the
//!   rules of section 2 with predicates and a record of this file's own.
//! - A begun frame with no image render against the model with no frame
//!   begun: the same events and state.
//!
//! I2 on a set: the model logs `Guarded::Frame(slot)`, which does not say
//! which set was written, so this file keeps the last render of every set
//! itself and requires it complete at each `SetWrite`.
//!
//! Where design/025 is open the file reads it one way, each place marked
//! `READING`.
//!
//! Mutations to check the built model with, each with the tests that
//! should fail:
//!
//! 1. A later render of a begun frame takes a slot (`begin_frame` does
//!    nothing but set the flag): `no_slot_wait_after_the_first_render`,
//!    `streams_frames_against_renders`, `seeded_runs`.
//! 2. `begin_frame` takes the slot: `begin_frame_never_waits`,
//!    `seeded_runs`.
//! 3. The slot's busy-until is set by the closing render only:
//!    `every_commit_sets_the_slots_busy_until`, `seeded_runs`.
//! 4. A closing render with no damaged tile clears the slot's busy-until,
//!    or leaves the frame open:
//!    `a_closing_render_without_damage_closes_at_the_last_value`.
//! 5. Every render of a begun frame writes set 0: `seeded_runs`,
//!    `every_commit_sets_the_slots_busy_until`.
//! 6. A reuse makes no wait, or takes the newest set, or waits for the
//!    whole slot: `past_the_bound_a_render_reuses_the_oldest_set`.
//! 7. `FRAME_SETS` compared with `>` for `>=` (one set too many): the
//!    same test.
//! 8. Compaction allowed in every group of a begun frame:
//!    `a_release_between_two_renders_adds_no_wait`, `seeded_runs`.
//! 9. The first group taken as the first render with a damaged tile, not
//!    the first render call: `a_first_render_without_damage_ends_the_turn`.
//! 10. The early guard of a later group still minds a due compaction, or
//!     its first early flush encodes it:
//!     `an_early_flush_in_a_later_group_ignores_a_due_compaction`.
//! 11. The turn to compact not given back by `begin_frame` (or no begun
//!     frame ever compacts):
//!     `a_compaction_due_at_the_start_goes_with_the_first_render`.
//! 12. `abandon_frame` frees the slot (clears its busy-until):
//!     `abandoned_frames_keep_their_slot_until_complete`, `seeded_runs`.
//! 13. The frame's log reset by each render, or not zeroed by
//!     `begin_frame`: `seeded_runs`,
//!     `fills_between_renders_wait_for_a_staging_set`.
//! 14. An image render writes the target's ready-at:
//!     `an_image_render_outside_a_frame_is_a_frame_of_one`.
//! 15. `wait_all` closes the open frame, or restarts its sets at 0:
//!     `every_commit_sets_the_slots_busy_until`.

use std::panic::{AssertUnwindSafe, catch_unwind};

use spinext_core::RasterId;
use spinext_metal::model::timeline::{
    CompactionRecord, EARLY_SETS, Early, Event, FRAME_SETS, FRAME_SLOTS, FrameWaits, Guarded,
    Model, RenderKind, Rendered, SetReuse, SetWrite, SlotState, TimelineValue,
};

/// SplitMix64: a fixed, seeded sequence.
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in [0, n).
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// True `p` times in 100.
    fn percent(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
}

fn tv(n: u64) -> TimelineValue {
    TimelineValue::new(n)
}

// ---- Reading the model ----

/// The waits of the last operation: (value, whether it blocked).
fn waits_of(m: &Model) -> Vec<(u64, bool)> {
    m.events()
        .iter()
        .filter_map(|e| match e {
            Event::Wait { value, blocked, .. } => Some((value.get(), *blocked)),
            _ => None,
        })
        .collect()
}

/// The last operation's choices of a staging set: (set, blocking waits).
fn choices_of(m: &Model) -> Vec<(usize, u64)> {
    m.events()
        .iter()
        .filter_map(|e| match e {
            Event::SetChoice {
                chosen,
                blocking_waits,
                ..
            } => Some((*chosen, *blocking_waits)),
            _ => None,
        })
        .collect()
}

/// The last operation's writes of a frame slot: (slot, busy-until,
/// completed).
fn slot_writes_of(m: &Model) -> Vec<(usize, Option<u64>, u64)> {
    m.events()
        .iter()
        .filter_map(|e| match e {
            Event::Write {
                what: Guarded::Frame(i),
                busy_until,
                completed,
            } => Some((*i, busy_until.map(|b| b.get()), completed.get())),
            _ => None,
        })
        .collect()
}

/// Whether the last operation wrote the compaction's table or encoded a
/// compaction.
fn compacted(m: &Model) -> bool {
    m.events().iter().any(|e| {
        matches!(
            e,
            Event::Compaction { .. }
                | Event::Write {
                    what: Guarded::Table,
                    ..
                }
        )
    })
}

/// The largest value with every value up to it finished on the queue.
fn finished_prefix(m: &Model) -> u64 {
    m.unfinished()
        .first()
        .map_or(m.issued().get(), |v| v.get() - 1)
}

/// Finishes every command buffer up to `value`, in commit order.
fn finish_up_to(m: &mut Model, value: u64) {
    for v in m.unfinished() {
        if v.get() <= value {
            m.finish(v).unwrap();
        }
    }
}

fn image(m: &mut Model) -> u64 {
    m.render_as(RenderKind::Image, true, false)
        .value
        .expect("a render with a damaged tile has a value")
        .get()
}

fn log(waits: u32, slot_waits: u32, set_waits: u32, set_reuses: u32) -> FrameWaits {
    FrameWaits {
        waits,
        slot_waits,
        set_waits,
        set_reuses,
    }
}

// ---- By hand: slots ----

/// Four frames of k images and a closing render, k = 1, 2, 16, their
/// fill queued first, no completion delivered. Begun, frame f takes slot
/// f mod 2; its first render waits once, for the last render of frame
/// f - 2, and its later renders make no wait at all. With a slot a
/// render, every later render of frames 1 to 3 waits.
///
/// Wrong model caught: a later render reclaiming a slot.
#[test]
#[ignore = "fs1"]
fn no_slot_wait_after_the_first_render() {
    for k in [1u64, 2, 16] {
        let mut m = Model::new();
        for f in 0..4u64 {
            m.begin_frame();
            m.queue(3);
            for r in 0..=k {
                let v = if r < k {
                    image(&mut m)
                } else {
                    m.render(true, false).get()
                };
                assert_eq!(v, f * (k + 1) + r + 1);
                m.check().unwrap();
                let want = if r == 0 && f >= 2 {
                    vec![((f - 1) * (k + 1), true)]
                } else {
                    vec![]
                };
                assert_eq!(waits_of(&m), want, "k {k}, frame {f}, render {r}");
                let w = *m.set_writes().last().unwrap();
                assert_eq!((w.slot, w.set), (f as usize % 2, r as usize));
            }
            assert!(!m.frame_open());
            let slot = u32::from(f >= 2);
            assert_eq!(m.frame_waits(), log(slot, slot, 0, 0), "k {k}, frame {f}");
        }

        let mut m = Model::new();
        for f in 0..4u64 {
            m.queue(3);
            let mut later = 0;
            for r in 0..=k {
                if r < k {
                    image(&mut m);
                } else {
                    m.render(true, false);
                }
                m.check().unwrap();
                if r > 0 {
                    later += waits_of(&m).iter().filter(|w| w.1).count() as u64;
                }
            }
            let want = if f == 0 { k - 1 } else { k };
            assert_eq!(later, want, "a slot a render: k {k}, frame {f}");
        }
    }
}

/// `begin_frame` with both slots busy makes no wait, no commit and no
/// write, and leaves the slots as they were; the wait is the first
/// render's with a damaged tile, not that of a render before it without
/// one.
///
/// Wrong model caught: `begin_frame`, or a render that draws nothing,
/// taking the slot.
#[test]
#[ignore = "fs1"]
fn begin_frame_never_waits() {
    let mut m = Model::new();
    m.render(true, false);
    m.render(true, false);
    m.begin_frame();
    assert!(m.frame_open());
    assert_eq!((m.timeline().waits(), m.issued()), (0, tv(2)));
    assert!(slot_writes_of(&m).is_empty());
    assert_eq!(m.frames(), [Some(tv(1)), Some(tv(2))]);

    let none = m.render_as(RenderKind::Image, false, false);
    assert_eq!(
        none,
        Rendered {
            value: None,
            earlier: vec![tv(1), tv(2)]
        }
    );
    assert_eq!((m.timeline().waits(), m.issued()), (0, tv(2)));
    assert_eq!(m.set_writes().len(), 2);
    assert!(m.frame_open());

    assert_eq!(image(&mut m), 3);
    assert_eq!(waits_of(&m), [(1, true)]);
    assert_eq!(slot_writes_of(&m), [(0, Some(1), 1)]);
    assert_eq!(m.frame_waits(), log(1, 1, 0, 0));
    m.check().unwrap();
}

/// Each render of an open frame moves its slot's busy-until to its own
/// value, so `wait_all` between two renders waits for every image so far
/// (one wait), leaves the frame open, and the next render takes the next
/// set. A waiting closing render waits once, for its own value, which
/// covers the images.
///
/// Wrong models caught: the busy-until set at the close; `wait_all`
/// closing the frame or restarting its sets.
#[test]
#[ignore = "fs1"]
fn every_commit_sets_the_slots_busy_until() {
    let mut m = Model::new();
    m.begin_frame();
    assert_eq!(m.frames(), [None, None]);
    for v in 1..=2 {
        assert_eq!(image(&mut m), v);
        assert_eq!(m.frames(), [Some(tv(v)), None]);
    }
    m.wait_all();
    assert_eq!(waits_of(&m), [(2, true)]);
    assert_eq!(m.frames(), [None, None]);
    assert!(m.frame_open());
    m.check().unwrap();

    assert_eq!(image(&mut m), 3);
    assert_eq!(slot_writes_of(&m), [(0, None, 2)]);
    assert_eq!(m.frames(), [Some(tv(3)), None]);
    assert_eq!(m.render(false, false), tv(4));
    assert_eq!(waits_of(&m), [(4, true)]);
    assert_eq!(m.frames(), [None, None]);
    assert!(!m.frame_open());
    m.check().unwrap();
    let want: Vec<SetWrite> = [(0, 0), (1, 0), (2, 2), (3, 2)]
        .into_iter()
        .map(|(set, completed)| SetWrite {
            slot: 0,
            set,
            value: tv(set as u64 + 1),
            before: None,
            completed: tv(completed),
        })
        .collect();
    assert_eq!(m.set_writes(), want);
    // The closing render's own wait: neither a slot's nor a staging set's.
    assert_eq!(m.frame_waits(), log(1, 0, 0, 0));
}

/// A closing render with no damaged tile after two images: no value, no
/// commit, no set, no wait; its token's `earlier` holds the last image's
/// value; the slot stays busy until it. With nothing committed in the
/// frame it closes with an empty token and no slot taken.
///
/// Wrong models caught: the slot freed at the close (the images' tables
/// rewritten while read); the frame left open.
#[test]
#[ignore = "fs1"]
fn a_closing_render_without_damage_closes_at_the_last_value() {
    let mut m = Model::new();
    m.begin_frame();
    image(&mut m);
    image(&mut m);
    let closed = m.render_as(RenderKind::InPlace, false, false);
    assert_eq!(
        closed,
        Rendered {
            value: None,
            earlier: vec![tv(2)]
        }
    );
    assert_eq!((m.issued(), m.timeline().waits()), (tv(2), 0));
    assert_eq!(m.frames(), [Some(tv(2)), None]);
    assert_eq!(m.set_writes().len(), 2);
    assert_eq!(m.target_ready_at(), tv(0));
    assert!(!m.frame_open());
    m.check().unwrap();

    m.begin_frame();
    let closed = m.render_as(RenderKind::InPlace, false, false);
    assert_eq!(closed.value, None);
    assert_eq!(closed.earlier, [tv(2)], "the frame before still runs");
    assert!(!m.frame_open());
    assert_eq!(m.frames(), [Some(tv(2)), None]);

    // The slot is the images' until value 2 completes.
    m.begin_frame();
    assert_eq!(image(&mut m), 3);
    assert_eq!(slot_writes_of(&m), [(1, None, 0)]);
    assert_eq!(m.render(true, false), tv(4));
    m.begin_frame();
    assert_eq!(image(&mut m), 5);
    assert_eq!(waits_of(&m), [(2, true)]);
    assert_eq!(
        *m.set_writes().last().unwrap(),
        SetWrite {
            slot: 0,
            set: 0,
            value: tv(5),
            before: Some(tv(1)),
            completed: tv(2),
        }
    );
    m.check().unwrap();
}

/// A frame abandoned after two images keeps its slot busy until the
/// second; `begin_frame` with a frame open abandons it the same way; a
/// frame abandoned with nothing committed takes no slot. None waits.
///
/// Wrong models caught: an abandoned slot freed at once; the next frame
/// writing the sets after the abandoned frame's in the same slot.
#[test]
#[ignore = "fs1"]
fn abandoned_frames_keep_their_slot_until_complete() {
    let mut m = Model::new();
    m.begin_frame();
    image(&mut m);
    image(&mut m);
    m.abandon_frame();
    assert!(!m.frame_open());
    assert_eq!(m.frames(), [Some(tv(2)), None]);

    m.begin_frame();
    assert_eq!(image(&mut m), 3);
    m.begin_frame();
    assert!(m.frame_open());
    assert_eq!(m.frames(), [Some(tv(2)), Some(tv(3))]);
    assert_eq!((m.issued(), m.timeline().waits()), (tv(3), 0));

    assert_eq!(m.render(true, false), tv(4));
    assert_eq!(waits_of(&m), [(2, true)]);
    assert_eq!(m.frame_waits(), log(1, 1, 0, 0));
    let w = m.set_writes();
    assert_eq!((w[2].slot, w[2].set), (1, 0));
    assert_eq!((w[3].slot, w[3].set, w[3].before), (0, 0, Some(tv(1))));

    m.begin_frame();
    assert_eq!(m.frame_waits(), log(0, 0, 0, 0));
    m.abandon_frame();
    assert_eq!(m.frames(), [Some(tv(4)), Some(tv(3))]);
    assert_eq!(m.render(true, false), tv(5));
    assert_eq!(waits_of(&m), [(3, true)]);
    m.check().unwrap();
}

/// The bound of 64 sets: 64 renders reuse none; the 65th and 66th reuse
/// sets 0 and 1, the frame's oldest, each after one wait for the render
/// that wrote the set, blocked if it still runs; the 129th reuses set 0
/// again. The slot's busy-until stays the last commit's. The next frame
/// in the slot waits once and starts at set 0.
///
/// Wrong models caught: no wait at a reuse (I2); a wait for the slot's
/// busy-until; the bound off by one; a reuse counted as a slot wait.
#[test]
#[ignore = "fs1"]
fn past_the_bound_a_render_reuses_the_oldest_set() {
    assert_eq!(FRAME_SETS, 64);
    for delivered in [0u64, 1, 129] {
        let mut m = Model::new();
        m.begin_frame();
        for v in 1..=64u64 {
            assert_eq!(image(&mut m), v);
            assert!(waits_of(&m).is_empty());
            assert_eq!(m.set_writes().last().unwrap().set as u64, v - 1);
        }
        assert!(m.set_reuses().is_empty());
        for v in 65..=129u64 {
            finish_up_to(&mut m, delivered.min(v - 1));
            assert_eq!(image(&mut m), v);
            m.check().unwrap();
            let held = v - 64;
            let blocked = held > delivered;
            assert_eq!(waits_of(&m), [(held, blocked)], "render {v}");
            let want = SetReuse {
                slot: 0,
                set: (held as usize - 1) % 64,
                held: tv(held),
                value: tv(v),
                blocked,
            };
            assert_eq!(*m.set_reuses().last().unwrap(), want);
            let w = *m.set_writes().last().unwrap();
            assert_eq!((w.slot, w.set, w.before), (0, want.set, Some(tv(held))));
            assert!(w.completed >= tv(held));
            let writes = slot_writes_of(&m);
            assert_eq!(writes, [(0, Some(held), w.completed.get())]);
            assert_eq!(m.frames(), [Some(tv(v)), None]);
        }
        let blocked = 65 - delivered.min(65) as u32;
        assert_eq!(m.frame_waits(), log(blocked, 0, 0, 65));

        assert_eq!(m.render(true, false), tv(130));
        assert_eq!(m.frame_waits().set_reuses, 66);
        m.render(true, false);
        m.begin_frame();
        assert_eq!(image(&mut m), 132);
        assert_eq!(waits_of(&m), [(130, true)]);
        let w = *m.set_writes().last().unwrap();
        assert_eq!((w.slot, w.set, w.before), (0, 0, Some(tv(129))));
        m.check().unwrap();
    }
}

/// Outside a begun frame an image render is a frame of one: the events
/// of a render in place, set 0 of its slot, a wait at the third; but the
/// target's ready-at does not move, and no frame opens or is logged.
#[test]
#[ignore = "fs1"]
fn an_image_render_outside_a_frame_is_a_frame_of_one() {
    let (mut a, mut b) = (Model::new(), Model::new());
    for n in 1..=5u64 {
        for m in [&mut a, &mut b] {
            m.queue(n);
        }
        assert_eq!(image(&mut a), n);
        assert_eq!(b.render(true, false), tv(n));
        assert_eq!(a.events(), b.events());
        assert_eq!(a.frames(), b.frames());
        assert_eq!(a.target_ready_at(), tv(0));
        assert!(!a.frame_open());
        let w = *a.set_writes().last().unwrap();
        assert_eq!((w.slot, w.set), ((n as usize - 1) % 2, 0));
        let waits: &[(u64, bool)] = if n < 3 { &[] } else { &[(n - 2, true)] };
        assert_eq!(waits_of(&a), waits);
        a.check().unwrap();
    }
    assert_eq!(a.frame_waits(), log(0, 0, 0, 0));
}

// ---- By hand: compaction and staging ----

/// A model with raster 0 (size 10) held and learned, value 1 complete.
fn one_held() -> (Model, RasterId) {
    let mut m = Model::new();
    let a = m.queue(10);
    assert_eq!(m.flush(false), Some(tv(1)));
    (m, a)
}

/// The next frame's first render, at `value`, carries the compaction
/// left due, after a wait for `settle`.
fn next_frame_compacts(m: &mut Model, settle: u64, value: u64) {
    assert!(m.compact_pending(), "left due");
    assert!(m.compaction_records().is_empty());
    m.begin_frame();
    assert_eq!(image(m), value);
    assert_eq!(waits_of(m), [(settle, true)]);
    assert_eq!(
        m.compaction_records(),
        [CompactionRecord {
            value: tv(value),
            flush_in_group: 0
        }]
    );
    assert!(!m.compact_pending());
    // Neither a slot's wait nor a staging set's.
    assert_eq!(m.frame_waits(), log(1, 0, 0, 0));
    m.check().unwrap();
}

/// A release between two renders of a begun frame makes a compaction
/// due; the renders after it neither wait nor compact, and the next
/// frame's first render does. Not begun, the second render waits for the
/// first.
///
/// Wrong model caught: every group allowed to compact.
#[test]
#[ignore = "fs1"]
fn a_release_between_two_renders_adds_no_wait() {
    let (mut m, a) = one_held();
    m.begin_frame();
    m.queue(2);
    assert_eq!(image(&mut m), 2);
    m.release(a).unwrap();
    assert!(m.compact_pending(), "holes 10 over live 0");
    for v in 3..=4 {
        let got = if v == 3 {
            image(&mut m)
        } else {
            m.render(true, false).get()
        };
        assert_eq!(got, v);
        assert!(waits_of(&m).is_empty() && !compacted(&m), "render {v}");
        assert!(m.compact_pending());
        m.check().unwrap();
    }
    assert_eq!(m.frame_waits(), log(0, 0, 0, 0));
    next_frame_compacts(&mut m, 2, 5);

    let (mut m, a) = one_held();
    m.queue(2);
    assert_eq!(image(&mut m), 2);
    m.release(a).unwrap();
    assert_eq!(image(&mut m), 3);
    assert_eq!(waits_of(&m), [(2, true)], "a slot a render waits");
    assert!(compacted(&m));
}

/// The same with a first render that has no damaged tile: it flushes in
/// a command buffer of its own, taking no slot, and its group was the
/// frame's one that may compact.
///
/// Wrong model caught: the first group found by the slot's sets (the
/// second render would compact and wait for value 2).
#[test]
#[ignore = "fs1"]
fn a_first_render_without_damage_ends_the_turn() {
    let (mut m, a) = one_held();
    m.begin_frame();
    let b = m.queue(2);
    let first = m.render_as(RenderKind::Image, false, false);
    assert_eq!(
        first,
        Rendered {
            value: None,
            earlier: vec![]
        }
    );
    assert_eq!((m.issued(), m.ready_at(b)), (tv(2), Ok(Some(tv(2)))));
    assert_eq!(m.frames(), [None, None]);
    m.release(a).unwrap();
    assert!(m.compact_pending());
    assert_eq!(image(&mut m), 3);
    assert!(waits_of(&m).is_empty() && !compacted(&m));
    let w = *m.set_writes().last().unwrap();
    assert_eq!((w.slot, w.set), (0, 0));
    assert_eq!(m.render(true, false), tv(4));
    assert!(waits_of(&m).is_empty() && !compacted(&m));
    m.check().unwrap();
    next_frame_compacts(&mut m, 2, 5);
}

/// An early flush with k = 0 in a later group of a begun frame, a
/// compaction due: made whether or not the compaction would wait, no
/// wait, no compaction; the closing render compacts nothing either. The
/// next frame's first early flush compacts.
///
/// Wrong models caught: the guard refusing for the due compaction; the
/// early flush encoding it.
#[test]
#[ignore = "fs1"]
fn an_early_flush_in_a_later_group_ignores_a_due_compaction() {
    for settled in [false, true] {
        let (mut m, a) = one_held();
        m.begin_frame();
        m.queue(2);
        assert_eq!(image(&mut m), 2);
        if settled {
            m.finish(tv(2)).unwrap();
        }
        m.release(a).unwrap();
        assert!(m.compact_pending());
        m.queue(1);
        assert_eq!(m.early_flush(), Early::Made(tv(3)), "settled {settled}");
        assert!(waits_of(&m).is_empty() && !compacted(&m));
        assert!(m.compact_pending());
        assert_eq!(m.early_records().last().unwrap().k, 0);
        m.check().unwrap();
        assert_eq!(m.render(true, false), tv(4));
        assert!(waits_of(&m).is_empty() && !compacted(&m));
        m.check().unwrap();

        finish_up_to(&mut m, 4);
        m.begin_frame();
        m.queue(1);
        assert_eq!(m.early_flush(), Early::Made(tv(5)));
        assert!(waits_of(&m).is_empty() && compacted(&m));
        assert_eq!(
            m.compaction_records(),
            [CompactionRecord {
                value: tv(5),
                flush_in_group: 0
            }]
        );
        m.check().unwrap();
    }
}

/// A compaction due when the frame begins is encoded by its first render
/// call, with a damaged tile or without.
///
/// Wrong models caught: no compaction in any begun frame; the turn not
/// given back by `begin_frame`.
#[test]
#[ignore = "fs1"]
fn a_compaction_due_at_the_start_goes_with_the_first_render() {
    for damaged in [true, false] {
        let (mut m, a) = one_held();
        m.release(a).unwrap();
        assert!(m.compact_pending());
        for (first, value) in [(true, 2), (false, 3)] {
            m.begin_frame();
            let r = m.render_as(RenderKind::Image, damaged, false);
            assert_eq!(r.value, damaged.then_some(tv(value)));
            assert_eq!(compacted(&m), first, "damaged {damaged}, first {first}");
            assert!(waits_of(&m).is_empty());
            m.check().unwrap();
        }
        assert_eq!(m.compactions(), 1);
        // Nothing damaged, queued or due: nothing committed.
        assert_eq!(m.issued(), tv(if damaged { 3 } else { 2 }));
    }
}

/// Fills queued between the renders of a begun frame, an early flush
/// before each: the first group's is made; the second group's finds
/// early set 0 read by the first's flush and is deferred, as is the
/// third's; the renders' flushes take staging sets 0 and 1, and the third
/// waits for set 0. No slot wait.
///
/// Wrong models caught: the wait logged as a slot's; the log reset by
/// each render.
#[test]
#[ignore = "fs1"]
fn fills_between_renders_wait_for_a_staging_set() {
    let mut m = Model::new();
    m.begin_frame();
    m.queue(1);
    assert_eq!(m.early_flush(), Early::Made(tv(1)));
    m.queue(1);
    assert_eq!(image(&mut m), 2);
    assert_eq!((waits_of(&m), choices_of(&m)), (vec![], vec![(0, 0)]));

    m.queue(1);
    assert_eq!(m.early_flush(), Early::Deferred);
    m.queue(1);
    assert_eq!(m.early_flush(), Early::Deferred);
    assert!(waits_of(&m).is_empty());
    assert_eq!(image(&mut m), 3);
    assert_eq!((waits_of(&m), choices_of(&m)), (vec![], vec![(1, 0)]));

    let c = m.queue(1);
    assert_eq!(m.early_flush(), Early::Deferred);
    assert_eq!(image(&mut m), 4);
    assert_eq!(waits_of(&m), [(2, true)]);
    assert_eq!(choices_of(&m), [(0, 1)]);
    assert_eq!(m.ready_at(c), Ok(Some(tv(4))));
    m.check().unwrap();

    assert_eq!(m.render(true, false), tv(5));
    assert!(
        waits_of(&m).is_empty(),
        "nothing queued, nothing waited for"
    );
    assert_eq!(m.frame_waits(), log(1, 0, 1, 0));
}

// ---- Streams: slots as frames against slots as renders ----

/// 400 streams of 24 frames (0 to 4 images, one in 20 with 60 to 69),
/// fills queued first with an early flush at times, given to a model that
/// begins each frame and to one that does not. Between calls the test
/// completes every command buffer up to the same render of both. No
/// raster is released, so nothing compacts.
///
/// Begun: no wait after a frame's first render but a reuse's past 64
/// sets, no staging-set wait at all, and never more renders complete than
/// a slot a render has at the same point: a begun frame waits for nothing
/// the other does not. (By induction: a slot a render holds at most two
/// renders in flight, so its render r leaves r - 2 complete; a begun
/// frame's first render waits at most for the last render of the frame
/// two before, and that is r - 2 or earlier.) An early flush may be made
/// in one model and deferred in the other, so the values may differ;
/// renders are matched by their place.
///
/// Wrong models caught: a later render reclaiming a slot; a reuse waiting
/// for more than its set's render.
#[test]
#[ignore = "fs1"]
fn streams_frames_against_renders() {
    let (mut blocked, mut later_waits, mut reuses) = ([0u64; 2], 0u64, 0u64);
    for seed in 0x0f50_0000..0x0f50_0000 + 400u64 {
        let mut rng = Rng(seed);
        let mut models = [Model::new(), Model::new()];
        // Each model's render values, by the render's place.
        let mut values: [Vec<u64>; 2] = [Vec::new(), Vec::new()];
        for frame in 0..24 {
            let images = if rng.percent(5) {
                60 + rng.below(10)
            } else {
                rng.below(5)
            } as usize;
            models[0].begin_frame();
            let (fills, early) = (rng.below(4), rng.percent(40));
            for m in &mut models {
                for n in 0..fills {
                    m.queue(1 + n);
                }
                if early && fills > 0 {
                    m.early_flush();
                    m.queue(1);
                }
            }
            for r in 0..=images {
                let at = format!("seed {seed:#x}, frame {frame}, render {r} of {images}");
                let issued = values[0].len();
                if issued > 0 && rng.percent(40) {
                    let upto = issued - 1 - rng.below(issued.min(12) as u64) as usize;
                    for (m, v) in models.iter_mut().zip(&values) {
                        finish_up_to(m, v[upto]);
                    }
                }
                let kind = if r < images {
                    RenderKind::Image
                } else {
                    RenderKind::InPlace
                };
                let mut done = [0; 2];
                for (i, m) in models.iter_mut().enumerate() {
                    let v = m.render_as(kind, true, false).value.expect("a value");
                    m.check().unwrap_or_else(|v| panic!("{at}: {v:?}"));
                    values[i].push(v.get());
                    let waits = waits_of(m);
                    blocked[i] += waits.iter().filter(|w| w.1).count() as u64;
                    if i == 0 && r > 0 {
                        let reuse = usize::from(r >= FRAME_SETS);
                        assert_eq!(waits.len(), reuse, "{at}: {waits:?}");
                    } else if i == 1 && r > 0 {
                        later_waits += waits.iter().filter(|w| w.1).count() as u64;
                    }
                    let prefix = finished_prefix(m);
                    done[i] = values[i].iter().filter(|&&v| v <= prefix).count();
                }
                assert!(done[0] <= done[1], "{at}: renders complete {done:?}");
            }
            let l = models[0].frame_waits();
            let over = (images + 1).saturating_sub(FRAME_SETS);
            assert!(l.slot_waits <= 1, "seed {seed:#x}, frame {frame}: {l:?}");
            assert_eq!(
                (l.set_waits, l.set_reuses as usize),
                (0, over),
                "seed {seed:#x}, frame {frame}"
            );
            reuses += over as u64;
        }
    }
    println!("blocked {blocked:?}, a slot a render's later waits {later_waits}, reuses {reuses}");
    assert!(blocked[0] > 0 && blocked[0] < blocked[1], "{blocked:?}");
    assert!(later_waits > 0 && reuses > 0);
}

// ---- A begun frame with no image ----

/// Everything of the model's state the queries give, but the records new
/// here.
fn state(m: &Model) -> String {
    format!(
        "{:?} {:?} {:?} {:?} {:?} {} {} {} {} {} {} {:?} {:?} {:?} {:?} {:?} {} {} {:?} {:?}",
        m.issued(),
        m.completed(),
        m.slots(),
        m.free_list(),
        m.pending(),
        m.queued_fills(),
        m.live(),
        m.holes(),
        m.compact_pending(),
        m.compactions(),
        m.grows(),
        m.layout_at(),
        m.staging(),
        m.staging_grown(),
        m.frames(),
        m.target_ready_at(),
        m.timeline().waits(),
        m.timeline().blocking_waits(),
        m.early_records(),
        m.compaction_records(),
    )
}

/// Seeded runs of the existing operations on two models, one of which
/// begins a frame at random points and closes it with its next render
/// (`render` in the frame, `render_as` outside one): after every
/// operation the same result, events and state. So a begun frame with no
/// image costs nothing, and `render_as` is `render`.
///
/// READING: `flush()`, and `raster_value` of a queued raster, are not
/// called inside a begun frame: whether such a flush may compact is open.
///
/// Wrong models caught: a wait or a poll made by `begin_frame`; a begun
/// frame's first group not compacting; the slot chosen otherwise.
#[test]
#[ignore = "fs1"]
fn a_begun_frame_with_no_image_is_a_render() {
    let mut begun = 0;
    for seed in 0x0f60_0000..0x0f60_0000 + 1_000u64 {
        let mut rng = Rng(seed);
        let (mut a, mut b) = (Model::new(), Model::new());
        let mut open = false;
        let mut rasters = 0u64;
        for step in 0..200 {
            if !open && rng.percent(15) {
                a.begin_frame();
                open = true;
                begun += 1;
            }
            let what = rng.below(100);
            let raster = RasterId(rng.below(rasters + 1) as u32);
            let (in_place, grow, x) = (rng.percent(75), rng.percent(20), rng.next());
            let unfinished = b.unfinished();
            let queued = b
                .slot_of(raster)
                .is_ok_and(|s| matches!(b.slots()[s as usize], SlotState::Queued { .. }));
            let mut results = Vec::new();
            for (begins, m) in [(true, &mut a), (false, &mut b)] {
                results.push(match what {
                    0..22 => format!("{:?}", m.queue(1 + x % 16)),
                    22..32 if m.queued_fills() > 0 => format!("{:?}", m.early_flush()),
                    32..46 if begins && !open => {
                        let kind = if in_place {
                            RenderKind::InPlace
                        } else {
                            RenderKind::Waited
                        };
                        let r = m.render_as(kind, true, grow);
                        format!("{:?}", r.value.expect("a value"))
                    }
                    32..46 => format!("{:?}", m.render(in_place, grow)),
                    46..50 if !open => format!("{:?}", m.flush(grow)),
                    50..66 => format!("{:?}", m.release(raster)),
                    66..70 if !(open && queued) => format!("{:?}", m.raster_value(raster)),
                    70..74 => format!("{:?}", m.wait_until(tv(x % (m.issued().get() + 1)))),
                    _ if unfinished.is_empty() => format!("{:?}", m.poll()),
                    _ => {
                        let v = unfinished[(x % unfinished.len() as u64) as usize];
                        format!("{:?}", m.finish(v))
                    }
                });
            }
            let at = format!("seed {seed:#x}, step {step}, op {what}, open {open}");
            assert_eq!(results[0], results[1], "{at}");
            assert_eq!(a.events(), b.events(), "{at}");
            assert_eq!(state(&a), state(&b), "{at}");
            match what {
                0..22 => rasters += 1,
                32..46 => open = false,
                _ => {}
            }
            assert_eq!(a.frame_open(), open, "{at}");
        }
    }
    assert!(begun > 0);
}

// ---- Seeded runs ----

#[derive(Clone, Copy, Debug)]
enum Op {
    Begin,
    Abandon,
    Queue(u64),
    Early,
    Render {
        kind: RenderKind,
        damaged: bool,
        grow: bool,
        /// Called through `Model::render` (a closing kind, damaged).
        plain: bool,
    },
    Release(usize),
    RasterValue(usize),
    Flush {
        grow: bool,
    },
    WaitAll,
    Poll,
    Finish(u64),
}

struct Ctx {
    step: usize,
    op: Op,
}

impl core::fmt::Display for Ctx {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "step {}, {:?}", self.step, self.op)
    }
}

macro_rules! ensure {
    ($ctx:expr, $cond:expr, $($fmt:tt)+) => {
        if !$cond {
            panic!("{}: {}", $ctx, format!($($fmt)+));
        }
    };
}

/// The test's own record of the frame, the slots, their sets and the
/// open group.
#[derive(Clone, Debug)]
struct Shadow {
    open: bool,
    /// Render calls made in the open frame, and whether one of them
    /// flushed something itself.
    calls: usize,
    flushed: bool,
    /// The open frame's slot, and its renders with a damaged tile.
    slot: Option<usize>,
    used: usize,
    /// Each slot's busy-until.
    busy: [Option<u64>; FRAME_SLOTS],
    /// The last render that wrote each set.
    holders: [[Option<u64>; FRAME_SETS]; FRAME_SLOTS],
    writes: usize,
    log: FrameWaits,
    /// The open group: early flushes made, whether it deferred.
    made: usize,
    deferred: bool,
    early_busy: [Option<u64>; EARLY_SETS],
}

impl Shadow {
    fn new() -> Self {
        Self {
            open: false,
            calls: 0,
            flushed: false,
            slot: None,
            used: 0,
            busy: [None; FRAME_SLOTS],
            holders: [[None; FRAME_SETS]; FRAME_SLOTS],
            writes: 0,
            log: FrameWaits::default(),
            made: 0,
            deferred: false,
            early_busy: [None; EARLY_SETS],
        }
    }

    /// Whether the open group is one after the frame's first that a
    /// render call closed with a flush: it may not compact.
    fn barred(&self) -> bool {
        self.open && self.flushed
    }

    /// READING: a frame whose render calls so far flushed nothing
    /// themselves. "The first group closed by a render call that
    /// flushes" would let the next group compact, and so wait for a
    /// raster of the frame before, which the must-pass forbids. Either
    /// outcome is accepted for a compaction due.
    fn undecided(&self) -> bool {
        self.open && self.calls > 0 && !self.flushed
    }

    fn close_group(&mut self) {
        self.made = 0;
        self.deferred = false;
    }
}

/// Counts over the runs: each rule reached.
#[derive(Clone, Debug, Default)]
struct Stats {
    begun_over_open: u64,
    abandoned_with_images: u64,
    abandoned_empty: u64,
    /// First renders that waited for their slot.
    slot_waits: u64,
    /// Later renders with the other slot busy: a slot a render would have
    /// waited.
    spared: u64,
    /// Later renders that waited for a staging set.
    set_waits: u64,
    /// Render calls in a barred group with a compaction due, and with one
    /// that a render not barred would encode.
    barred_due: u64,
    barred_would_compact: u64,
    /// Early flushes made with k = 0 in a barred group, one due.
    barred_early: u64,
    /// Early flushes deferred in a barred group because set 0 is busy.
    barred_early_busy: u64,
    /// Compactions by a begun frame's first render call.
    first_compactions: u64,
    /// Undecided render calls with a compaction due (see
    /// [`Shadow::undecided`]).
    undecided_due: u64,
    /// Calls without a damaged tile: first of a frame with a flush, and
    /// closing with images running.
    first_undamaged: u64,
    closed_undamaged: u64,
    wait_all_open: u64,
}

fn pick_op(rng: &mut Rng, m: &Model, sh: &Shadow, live: &[usize]) -> Op {
    let size = |rng: &mut Rng| 1 + rng.below(16);
    let raster =
        |rng: &mut Rng| (!live.is_empty()).then(|| live[rng.below(live.len() as u64) as usize]);
    match rng.below(100) {
        0..8 => Op::Begin,
        8..10 if sh.open => Op::Abandon,
        8..10 => Op::Begin,
        10..28 => Op::Queue(size(rng)),
        28..36 if m.queued_fills() > 0 => Op::Early,
        28..36 => Op::Queue(size(rng)),
        36..60 => {
            // Fewer renders in a frame than sets: the by-hand test has
            // the reuse.
            let image = sh.used < 20 && rng.percent(if sh.open { 75 } else { 30 });
            let in_place = rng.percent(75);
            let kind = match (image, in_place) {
                (true, _) => RenderKind::Image,
                (_, true) => RenderKind::InPlace,
                _ => RenderKind::Waited,
            };
            // READING: `render()` with no damaged tile waits for nothing
            // today; what it does for a begun frame's images is open, so
            // a call without damage is one in place or an image's.
            let damaged = kind == RenderKind::Waited || rng.percent(75);
            Op::Render {
                kind,
                damaged,
                grow: rng.percent(20),
                plain: damaged && !image && rng.percent(50),
            }
        }
        60..76 => raster(rng).map_or(Op::Queue(size(rng)), Op::Release),
        // READING: no flush of its own inside a begun frame (see
        // `a_begun_frame_with_no_image_is_a_render`).
        76..78 if !sh.open => raster(rng).map_or(Op::Poll, Op::RasterValue),
        78..80 if !sh.open => Op::Flush {
            grow: rng.percent(20),
        },
        80..81 => Op::WaitAll,
        81..84 => Op::Poll,
        _ => {
            let unfinished = m.unfinished();
            if unfinished.is_empty() {
                Op::Poll
            } else {
                // Any one: a status may be seen before an earlier one's.
                Op::Finish(unfinished[rng.below(unfinished.len() as u64) as usize].get())
            }
        }
    }
}

struct Before {
    issued: u64,
    queued: usize,
    due: bool,
    compactions: u32,
    target: u64,
    waits: u64,
    /// The finished prefix: what the call's first poll sees.
    prefix: u64,
}

fn before(m: &Model) -> Before {
    Before {
        issued: m.issued().get(),
        queued: m.queued_fills(),
        due: m.compact_pending(),
        compactions: m.compactions(),
        target: m.target_ready_at().get(),
        waits: m.timeline().waits(),
        prefix: finished_prefix(m),
    }
}

/// A render call of any kind, in a begun frame or not, against section 2.
fn check_render(ctx: &Ctx, m: &mut Model, sh: &mut Shadow, st: &mut Stats) {
    let Op::Render {
        kind,
        damaged,
        grow,
        plain,
    } = ctx.op
    else {
        unreachable!()
    };
    let b = before(m);
    let (value, earlier) = if plain {
        let v = m.render(kind == RenderKind::InPlace, grow);
        (Some(v.get()), None)
    } else {
        let r = m.render_as(kind, damaged, grow);
        let earlier: Vec<u64> = r.earlier.iter().map(|v| v.get()).collect();
        (r.value.map(|v| v.get()), Some(earlier))
    };
    let completed = m.completed().get();
    let waits = waits_of(m);
    let choices = choices_of(m);
    let set_waits: u64 = choices.iter().map(|c| c.1).sum();
    let encoded = m.compactions() - b.compactions;
    let waited = kind == RenderKind::Waited;

    // Compaction: only the frame's first group.
    let (barred, undecided) = (sh.barred(), sh.undecided());
    let may_compact = b.due && sh.made == 0 && !barred;
    if barred || !b.due || sh.made > 0 {
        ensure!(
            ctx,
            encoded == 0 && !compacted(m) && m.compact_pending() == b.due,
            "a compaction encoded, settled or cancelled: due {}, barred {barred}, early {}",
            b.due,
            sh.made
        );
    } else if !undecided {
        ensure!(ctx, !m.compact_pending(), "the due compaction left");
    }
    st.barred_due += u64::from(barred && b.due);
    st.barred_would_compact += u64::from(barred && b.due && sh.made == 0);
    st.undecided_due += u64::from(undecided && b.due);
    st.first_compactions += u64::from(sh.open && sh.calls == 0 && encoded > 0);

    // The slot and the set.
    let first = !sh.open || sh.used == 0;
    let mut slot_wait = None;
    let slot = damaged.then(|| {
        if !first {
            return sh.slot.expect("the frame's slot");
        }
        // The first complete as the call polls, else the oldest.
        let slot = (0..FRAME_SLOTS)
            .find(|&i| sh.busy[i].is_none_or(|v| v <= b.prefix))
            .unwrap_or_else(|| usize::from(sh.busy[1] < sh.busy[0]));
        slot_wait = sh.busy[slot];
        slot
    });
    let slot_blocked = slot_wait.is_some_and(|v| v > b.prefix);
    let writes = slot_writes_of(m);
    let new = &m.set_writes()[sh.writes..];
    if let Some(slot) = slot {
        let set = if first { 0 } else { sh.used };
        ensure!(ctx, new.len() == 1, "set writes {new:?}");
        let w = new[0];
        ensure!(
            ctx,
            (w.slot, w.set) == (slot, set),
            "wrote slot {} set {}, want slot {slot} set {set}",
            w.slot,
            w.set
        );
        let holder = sh.holders[slot][set];
        ensure!(
            ctx,
            w.before.map(|v| v.get()) == holder && holder <= Some(w.completed.get()),
            "I2: set written at completed {:?}, last read by {holder:?}, recorded {:?}",
            w.completed,
            w.before
        );
        ensure!(
            ctx,
            writes == [(slot, slot_wait, w.completed.get())],
            "slot writes {writes:?}, want slot {slot} busy until {slot_wait:?}"
        );
        ensure!(
            ctx,
            value == Some(b.issued + 1) && w.value.get() == b.issued + 1,
            "value {value:?}, recorded {:?}, issued before {}",
            w.value,
            b.issued
        );
        sh.holders[slot][set] = value;
        sh.writes += 1;
        if !first && sh.busy[1 - slot].is_some_and(|v| v > b.prefix) {
            st.spared += 1;
        }
    } else {
        ensure!(
            ctx,
            value.is_none() && new.is_empty() && writes.is_empty(),
            "a render without damage: value {value:?}, writes {new:?} {writes:?}"
        );
    }
    let commits = m.issued().get() - b.issued;
    ensure!(
        ctx,
        match (damaged, b.queued > 0, may_compact) {
            (true, _, _) | (_, true, _) => commits == 1,
            (_, _, true) => commits <= 1,
            _ => commits == 0,
        },
        "{commits} command buffers, {} fills queued",
        b.queued
    );
    ensure!(ctx, m.queued_fills() == 0, "fills left queued");
    ensure!(
        ctx,
        choices.len() == usize::from(b.queued > 0),
        "staging choices {choices:?}"
    );
    let target = match kind {
        RenderKind::Image => b.target,
        _ => value.unwrap_or(b.target),
    };
    ensure!(
        ctx,
        m.target_ready_at().get() == target,
        "target ready at {:?}, want {target}",
        m.target_ready_at()
    );

    // The busy-until, set at this commit.
    if let Some(slot) = slot {
        sh.busy[slot] = value;
    }
    let held = sh.busy.iter().flatten().count();
    let want: Vec<u64> = if waited {
        sh.busy = [None; FRAME_SLOTS];
        vec![]
    } else {
        let mut v: Vec<u64> = (0..FRAME_SLOTS)
            .filter(|&i| Some(i) != slot)
            .filter_map(|i| sh.busy[i])
            .filter(|&v| v > completed)
            .collect();
        v.sort_unstable();
        v
    };
    if let Some(earlier) = earlier {
        ensure!(ctx, earlier == want, "earlier {earlier:?}, want {want:?}");
    }

    // The waits: the slot's, a staging set's, a compaction's, and a
    // waited render's own. None other.
    let blocked = waits.iter().filter(|w| w.1).count();
    if !may_compact {
        let own = if waited { held } else { 0 };
        let want = usize::from(slot_wait.is_some()) + set_waits as usize + own;
        ensure!(ctx, waits.len() == want, "waits {waits:?}, want {want}");
        if !waited {
            let want = usize::from(slot_blocked) + set_waits as usize;
            ensure!(ctx, blocked == want, "waits {waits:?}, want {want} blocked");
        }
    }
    if sh.open {
        sh.log.waits += blocked as u32;
        sh.log.slot_waits += u32::from(slot_blocked);
        sh.log.set_waits += set_waits as u32;
        st.slot_waits += u64::from(slot_blocked);
        st.set_waits += u64::from(sh.calls > 0 && set_waits > 0);
        let flushed = b.queued > 0 || encoded > 0;
        if !damaged {
            st.first_undamaged += u64::from(sh.calls == 0 && flushed);
            let running = sh
                .slot
                .and_then(|s| sh.busy[s])
                .is_some_and(|v| v > completed);
            st.closed_undamaged += u64::from(kind != RenderKind::Image && running);
        }
        sh.calls += 1;
        sh.flushed |= flushed;
        sh.used += usize::from(damaged);
        sh.slot = sh.slot.or(slot);
        sh.open = kind == RenderKind::Image;
    }
    sh.close_group();
}

/// An early flush: design/019's rules, but in a group that may not
/// compact a due compaction neither defers nor is encoded.
fn check_early(ctx: &Ctx, m: &mut Model, sh: &mut Shadow, st: &mut Stats) {
    let b = before(m);
    let got = m.early_flush();
    let completed = m.completed().get();
    ensure!(
        ctx,
        m.timeline().waits() == b.waits,
        "an early flush waited: {:?}",
        m.events()
    );
    let k = sh.made;
    if sh.barred() {
        ensure!(
            ctx,
            !compacted(m) && m.compact_pending() == b.due,
            "an early flush of a later group compacted"
        );
        let busy = k < EARLY_SETS && sh.early_busy[k].is_some_and(|v| v > completed);
        let want = !sh.deferred && k < EARLY_SETS && !busy;
        ensure!(
            ctx,
            matches!(got, Early::Made(_)) == want,
            "{got:?} at k {k}: deferred {}, set busy {busy}, compaction due {}",
            sh.deferred,
            b.due
        );
        st.barred_early += u64::from(want && k == 0 && b.due);
        st.barred_early_busy += u64::from(!sh.deferred && k == 0 && busy);
    }
    match got {
        Early::Made(v) => {
            ensure!(ctx, k < EARLY_SETS, "early flush {k}");
            sh.early_busy[k] = Some(v.get());
            sh.made += 1;
        }
        Early::Deferred => sh.deferred = true,
    }
}

fn run(seed: u64, st: &mut Stats) {
    let mut rng = Rng(seed);
    let mut m = Model::new();
    let mut sh = Shadow::new();
    let mut live: Vec<usize> = Vec::new();
    for step in 0..200 {
        let op = pick_op(&mut rng, &m, &sh, &live);
        let ctx = Ctx { step, op };
        let b = before(&m);
        match op {
            Op::Begin | Op::Abandon => {
                let images = sh.open && sh.used > 0;
                if matches!(op, Op::Begin) {
                    st.begun_over_open += u64::from(sh.open);
                    m.begin_frame();
                    sh.log = FrameWaits::default();
                } else {
                    st.abandoned_with_images += u64::from(images);
                    st.abandoned_empty += u64::from(!images);
                    m.abandon_frame();
                }
                sh.open = matches!(op, Op::Begin);
                (sh.calls, sh.flushed) = (0, false);
                (sh.slot, sh.used) = (None, 0);
                ensure!(
                    ctx,
                    m.timeline().waits() == b.waits
                        && m.issued().get() == b.issued
                        && m.queued_fills() == b.queued
                        && slot_writes_of(&m).is_empty(),
                    "waited, committed, flushed or wrote: {:?}",
                    m.events()
                );
            }
            Op::Queue(size) => live.push(m.queue(size).0 as usize),
            Op::Early => check_early(&ctx, &mut m, &mut sh, st),
            Op::Render { .. } => check_render(&ctx, &mut m, &mut sh, st),
            Op::Release(r) => {
                live.retain(|&x| x != r);
                m.release(RasterId(r as u32)).unwrap();
                ensure!(ctx, m.issued().get() == b.issued, "a release committed");
            }
            Op::RasterValue(r) => {
                let id = RasterId(r as u32);
                let slot = m.slot_of(id).unwrap() as usize;
                let queued = matches!(m.slots()[slot], SlotState::Queued { .. });
                m.raster_value(id).unwrap();
                if queued {
                    sh.close_group();
                }
            }
            Op::Flush { grow } => {
                m.flush(grow);
                sh.close_group();
            }
            Op::WaitAll => {
                m.wait_all();
                let mut want: Vec<u64> = sh.busy.iter().flatten().copied().collect();
                want.sort_unstable();
                let got: Vec<u64> = waits_of(&m).iter().map(|w| w.0).collect();
                ensure!(ctx, got == want, "waits {got:?}, want {want:?}");
                st.wait_all_open += u64::from(sh.open && sh.used > 0);
                sh.busy = [None; FRAME_SLOTS];
            }
            Op::Poll => {
                m.poll();
            }
            Op::Finish(v) => m.finish(tv(v)).unwrap(),
        }
        ensure!(ctx, m.frame_open() == sh.open, "frame open: {}", !sh.open);
        let busy = m.frames().map(|v| v.map(|v| v.get()));
        ensure!(ctx, busy == sh.busy, "slots {busy:?}, want {:?}", sh.busy);
        ensure!(ctx, m.set_writes().len() == sh.writes, "a set written");
        ensure!(ctx, m.set_reuses().is_empty(), "a set reused");
        ensure!(
            ctx,
            m.frame_waits() == sh.log && sh.log.slot_waits <= 1,
            "the frame's log {:?}, want {:?}",
            m.frame_waits(),
            sh.log
        );
        if let Err(v) = m.check() {
            panic!("{ctx}: the model's own check: I{} {}", v.invariant, v.what);
        }
    }
}

/// Seeded runs of every operation, 200 a seed, completions in any order.
///
/// Pins: a frame's first render with a damaged tile takes the first
/// complete slot, else the oldest, with the frame's one slot wait; each
/// later one takes the next set of that slot, with no wait but for a
/// staging set; I2 on every write of a set, against this file's own
/// record; the slot's busy-until after every commit; a call without a
/// damaged tile; the token's `earlier`; only the frame's first flushing
/// group compacts, early flushes included; `begin_frame` and
/// `abandon_frame` do nothing but open and close; the frame's log.
#[test]
#[ignore = "fs1"]
fn seeded_runs() {
    let mut st = Stats::default();
    for seed in 0x0f70_0000..0x0f70_0000 + 3_000u64 {
        let r = catch_unwind(AssertUnwindSafe(|| run(seed, &mut st)));
        if let Err(e) = r {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            panic!("seed {seed:#x}: {msg}");
        }
    }
    println!("{st:?}");
    for (name, n) in [
        ("begun_over_open", st.begun_over_open),
        ("abandoned_with_images", st.abandoned_with_images),
        ("abandoned_empty", st.abandoned_empty),
        ("slot_waits", st.slot_waits),
        ("spared", st.spared),
        ("set_waits", st.set_waits),
        ("barred_due", st.barred_due),
        ("barred_would_compact", st.barred_would_compact),
        ("barred_early", st.barred_early),
        ("barred_early_busy", st.barred_early_busy),
        ("first_compactions", st.first_compactions),
        ("undecided_due", st.undecided_due),
        ("first_undamaged", st.first_undamaged),
        ("closed_undamaged", st.closed_undamaged),
        ("wait_all_open", st.wait_all_open),
    ] {
        assert!(n > 0, "{name} never reached: {st:?}");
    }
}
