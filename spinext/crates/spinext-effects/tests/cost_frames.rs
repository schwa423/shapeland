// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What frames are told to have made (design/035, section 2), on `cpu`,
//! over many frames of a scene of three sessions, held to what was asked of
//! the passes and the renderer (`cost_world`). Run in release.

mod cost_world;

use std::collections::BTreeSet;

use cost_world::{
    HIGH, INNER, LOW, ONE, OUTER, ROOT, Recorder, SHADES, SIDE, Shared, Step, TWO, Traced, What,
    World, is_panel, session_of,
};
use shapeland_effects::{
    Amount, FrameCost, NodeId, NodeWork, Reason, SessionId, SessionReport, Times, tell,
};
use spinext_core::Rect;
use spinext_cpu::CpuRenderer;
use spinext_effects::{CpuPasses, Passes};
use spinext_testkit::rng::Rng;

const EFFECTS: [NodeId; 5] = [OUTER, INNER, SIDE, LOW, HIGH];

/// Calls `f` with a scene, the passes and the log of what is asked of them.
fn with_world(f: impl FnOnce(&mut World, &mut dyn Passes, &Shared)) {
    let log = Shared::default();
    let (mut r, mut passes) = (
        Traced {
            inner: CpuRenderer::new(),
            log: Shared::clone(&log),
        },
        CpuPasses::new(),
    );
    let mut on = passes.on(&mut r);
    let on = &mut Recorder::new(&mut on, &log);
    let mut world = World::new(on);
    f(&mut world, on, &log);
    world.close(on);
}

/// Holds the work told of a frame to what the log says was asked for in it:
/// each node drawn has its own calls and images, and no other has any.
/// Empties the log.
fn check(step: &Step, world: &World, log: &Shared, what: &str) {
    let (calls, created) = {
        let mut log = log.borrow_mut();
        assert_eq!(log.named, None, "{what}: a node is left current");
        (
            std::mem::take(&mut log.calls),
            std::mem::take(&mut log.created),
        )
    };
    let told: Vec<NodeId> = step.work.iter().map(|w| w.node).collect();
    let mut want: Vec<NodeId> = step.drawn.iter().chain(&SHADES).copied().collect();
    want.sort_unstable();
    let mut sorted = told.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, want, "{what}: every node drawn, once");

    for &node in &EFFECTS {
        let own = calls
            .iter()
            .filter(|c| c.named.is_some_and(|n| n.0 == node));
        let (mut area, mut passes) = (0, 0);
        for call in own {
            let held = world.held(node);
            let (into, level) = match call.what {
                What::Render { into, area: pixels } => {
                    area += pixels;
                    passes += 1;
                    (into, held.input)
                }
                What::Blur { into, passes: n } => {
                    passes += n;
                    (into, held.output)
                }
                What::Copy | What::Shadows => continue,
            };
            // The name is the image's owner, which no name can change.
            if let Some(level) = level {
                assert_eq!(into, level.image, "{what}: {call:?} is of {node:?}");
            }
            let as_panel = call.named.map(|n| n.1);
            assert_eq!(as_panel, Some(is_panel(node)), "{what}: {call:?}");
        }
        let images = created.iter().filter(|(of, _)| *of == Some(node));
        let bytes: u64 = images.map(|(_, bytes)| bytes).sum();
        if step.drawn.contains(&node) {
            let made = NodeWork {
                node,
                session: session_of(node),
                area,
                passes,
                bytes,
            };
            assert_eq!(step.work(node), made, "{what}");
        } else {
            assert_eq!((area, passes, bytes), (0, 0, 0), "{what}: {node:?}");
        }
    }
    for call in &calls {
        // The shadows are asked for after the blurs' frame, which ends its
        // last node; all else is some node's.
        let is_named = call.named.is_some();
        assert_eq!(is_named, call.what != What::Shadows, "{what}: {call:?}");
    }

    // Never quiet: what has a charge is drawn or listed.
    let decisions = &step.decisions;
    let refused = decisions.refusals.iter().map(|r| r.node);
    let mut settled: Vec<NodeId> = refused.chain(told).collect();
    let mut charged: Vec<NodeId> = decisions.charges.iter().map(|c| c.node).collect();
    settled.sort_unstable();
    charged.sort_unstable();
    assert_eq!(settled, charged, "{what}: drawn or refused, once");
    for refusal in &decisions.refusals {
        assert_eq!(refusal.reason, Reason::Limit(Amount::Passes), "{what}");
        assert_eq!(refusal.session, session_of(refusal.node), "{what}");
    }
}

/// Over 240 frames of a scene that is edited, moved, cut, faded and limited
/// at random, the work told of each node is what was asked for it: pixels
/// rendered, passes, and bytes of images created. It never passes the
/// charge in area and passes, and is the charge whenever nothing was kept.
///
/// Catches: a render or a blur told of the node before or of the one that
/// encloses it; overlapping rects counted twice; an image created and let go
/// within a frame left out, or one that stays counted again; a copy counted
/// as a pass; a node in two sessions' names; a fallback told as work or not
/// listed.
#[test]
fn work_is_what_was_asked_for_each_node() {
    with_world(|world, on, log| {
        let mut rng = Rng::new(0x035);
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for i in 0..240 {
            let what = format!("frame {i}");
            let is_anew = i % 20 == 0;
            if is_anew {
                world.forget(on);
            }
            let start = on.log();
            let step = world.step(on).unwrap();
            let done = on.log().since(&start);
            let told: u64 = step.work.iter().map(|w| w.passes).sum();
            assert_eq!(told + done.shadow_passes, done.passes(), "{what}");
            if done.copies > 0 {
                seen.insert("copies");
            }
            check(&step, world, log, &what);
            for &node in &step.drawn {
                let (charge, work) = (step.charge(node), step.work(node));
                assert!(work.area <= charge.area, "{what}: {work:?}");
                assert!(work.passes <= charge.passes, "{what}: {work:?}");
                if is_anew {
                    let all = (charge.area, charge.passes);
                    assert_eq!((work.area, work.passes), all, "{what}: {node:?}");
                    assert!(work.bytes >= charge.images, "{what}: {work:?}");
                }
                seen.insert(match work.area {
                    0 if work.passes == 0 => "hit",
                    0 => "blur alone",
                    area if area < charge.area => "part",
                    _ => "whole",
                });
            }
            if !step.decisions.refusals.is_empty() {
                seen.insert("refused");
            }
            world.change(&mut rng);
        }
        let all = ["blur alone", "copies", "hit", "part", "refused", "whole"];
        assert_eq!(seen, BTreeSet::from(all), "the scene does all of this");
    });
}

/// A frame in which the k-th call fails tells no work, for every k. The next
/// one tells all that it makes anew, and of what the failed one finished
/// nothing.
///
/// Catches: work of the failed frame carried into the next one; a level
/// that counts as kept though its frame failed, told as a hit.
#[test]
fn after_a_failed_frame_all_that_is_made_is_told() {
    let mut failed_in = BTreeSet::new();
    for k in 0.. {
        let mut is_over = false;
        with_world(|world, on, log| {
            world.shades_change = false;
            world.step(on).unwrap();
            world.forget(on);
            {
                let mut log = log.borrow_mut();
                log.calls.clear();
                log.created.clear();
                log.fail_after = Some(k);
            }
            if world.step(on).is_ok() {
                log.borrow_mut().fail_after = None;
                is_over = true;
                return;
            }
            // The failed call is not in the list: the one after the last.
            assert_eq!(log.borrow().calls.len(), k, "the call that failed");
            let is_in_panels = k >= 6;
            failed_in.insert(is_in_panels);
            {
                let mut log = log.borrow_mut();
                log.calls.clear();
                log.created.clear();
            }
            let step = world.step(on).unwrap();
            let what = format!("after call {k} failed");
            check(&step, world, log, &what);
            assert_eq!(step.drawn.len(), EFFECTS.len(), "{what}");
            for node in EFFECTS {
                let (charge, work) = (step.charge(node), step.work(node));
                // The blurs were done when a panel failed, and are kept.
                let is_kept = is_in_panels && !is_panel(node);
                let want = if is_kept {
                    (0, 0)
                } else {
                    (charge.area, charge.passes)
                };
                assert_eq!((work.area, work.passes), want, "{what}: {node:?}");
            }
        });
        if is_over {
            assert_eq!(k, 10, "a render and a blur for each of five nodes");
            break;
        }
    }
    assert_eq!(failed_in, BTreeSet::from([false, true]));
}

/// The report of `session`.
fn of(reports: &[SessionReport], session: SessionId) -> &SessionReport {
    let mut own = reports.iter().filter(|r| r.session == session);
    let report = own.next().expect("a report");
    assert!(own.next().is_none(), "one report");
    report
}

/// An edit in session 1's blur makes a part of session 2's panel anew. The
/// root is told so. Session 2's whole report is that of a frame in which
/// nothing was made, and so is session 1's; and no report but the root's has
/// a frame in it, though the work names their nodes.
///
/// Catches: work given to its node's own session (Q3, answer (a)), which
/// tells an app that what lies beneath its panel changed; a charge that
/// follows from what is kept.
#[test]
fn only_the_root_learns_that_a_panel_was_made_anew() {
    with_world(|world, on, _| {
        world.step(on).unwrap();
        let reports = |step: &Step, frame: u64| {
            let cost = FrameCost {
                frame,
                work: step.work.clone(),
                times: Times::Unavailable,
            };
            let told = tell(
                ROOT,
                &step.scene,
                &step.decisions,
                std::slice::from_ref(&cost),
            );
            assert_eq!(of(&told, ROOT).frames, [cost]);
            told
        };
        let still = world.step(on).unwrap();
        assert_eq!(still.work(LOW).passes, 0);
        let before = reports(&still, 1);
        // On the surface (50, 40) to (58, 44), which the panel shows.
        world.outer.damage = vec![Rect::new(42, 32, 50, 36)];
        let edited = world.step(on).unwrap();
        assert!(edited.work(LOW).area > 0, "{:?}", edited.work);
        let after = reports(&edited, 2);
        for session in [ONE, TWO] {
            assert_eq!(of(&before, session), of(&after, session));
            assert!(of(&after, session).frames.is_empty());
        }
        assert_ne!(of(&before, ROOT), of(&after, ROOT));
    });
}
