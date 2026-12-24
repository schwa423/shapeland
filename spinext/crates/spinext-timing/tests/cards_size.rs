// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A shadow that grows too large for an image, by a second reader of
//! design/035's step c3: before it, such a shadow was no entry of the
//! decision at all, and now it is one that is refused. `cards_costs.rs` has
//! one that is too large from the start; these have the frames on both sides
//! of the change, and sizes near the end of the numbers. On `cpu`.

#![cfg(target_os = "macos")]

mod cards_common;

use cards_common::{Desk, meet, node, plan};
use shapeland_effects::{Conditions, Decisions, Entry, Limits, NodeId, Reason, SessionId, decide};
use spinext_core::{Rect, SurfaceSize};
use spinext_timing::cards::cost::{Costed, Costs, Report, Timers, Untimed};
use spinext_timing::cards::shadow::{ShadowNode, Shadows};

const SIZE: SurfaceSize = SurfaceSize::new(200, 160);

/// `n` with a caster of `size`.
fn sized(n: ShadowNode, size: [f64; 2]) -> ShadowNode {
    let mut n = n;
    n.shadow.caster.size = size;
    n
}

/// The decision on `nodes`, as `Shadows::frame` makes it.
fn decided(shadows: &Shadows, nodes: &[ShadowNode]) -> Decisions {
    let entries: Vec<Entry> = nodes.iter().filter_map(|n| shadows.entry(n)).collect();
    let conditions = Conditions {
        image_item: true,
        omits_effects: false,
    };
    let display = [SIZE.width, SIZE.height];
    decide(
        SessionId(0),
        &entries,
        display,
        conditions,
        &Limits::DEFAULT,
    )
}

/// A shadow that outgrows every image goes from the screen in that frame,
/// with its damage, and the frames after it at rest damage nothing. The image
/// it had is held as a hidden one's is, there being room, so that it is back
/// without a pass when it shrinks again. The shadow beside it stays.
///
/// 40000 pixels are too many at the working scale of 2 as well, so the test
/// does not hang on which one sigma 4 has.
///
/// Catches: the old shadow left on the screen; damage for a shadow that is
/// not drawn; the held image let go, or drawn for the size it is not of; the
/// refused shadow's own charge counted against the images held, which would
/// push out the one it had.
#[test]
fn a_shadow_outgrows_its_image_and_comes_back() {
    let mut d = Desk::new(SIZE, Limits::DEFAULT);
    let (small, beside) = (node(1), node(2));
    let long = sized(small, [40_000.0, 40.0]);
    let area = meet(plan(&small).bounds, Rect::of_surface(SIZE));
    assert_eq!(d.show(&[small, beside], "small").made.len(), 2);
    let kept = d.shadows.kept(NodeId(1));
    assert!(kept.is_some());

    let refusals = decided(&d.shadows, &[long, beside]).refusals;
    let refused: Vec<_> = refusals.iter().map(|r| (r.node, r.reason)).collect();
    assert_eq!(refused, [(NodeId(1), Reason::Size)]);

    let grown = d.show(&[long, beside], "too long");
    assert_eq!(grown.items[0], None);
    assert!(grown.items[1].is_some());
    assert_eq!(grown.made, []);
    assert_eq!(grown.damage, [area]);
    assert_eq!(d.shadows.kept(NodeId(1)), kept, "held while there is room");
    assert_eq!(d.show(&[long, beside], "too long still").damage, []);

    let back = d.show(&[small, beside], "small again");
    assert!(back.items[0].is_some());
    assert_eq!(back.made, []);
    assert_eq!(back.damage, [area]);
}

/// A frame with this report and no times.
struct Reported(Report, Untimed);

impl Costed for Reported {
    fn timers(&mut self) -> Option<&mut dyn Timers> {
        Some(&mut self.1)
    }

    fn report(&self) -> Option<&Report> {
        Some(&self.0)
    }
}

/// Two shadows as large as numbers go: each is charged nearly `u64::MAX`
/// bytes, which no sum of two may exceed in silence or in a panic. Both are
/// refused by name, the small one in front of them is drawn, and the text has
/// the most that a number holds: (2^64 - 1) / 10^6 megabytes.
///
/// Catches: a sum that overflows, in the decision, in the images held or in
/// the text; a small shadow pushed out by charges that take nothing.
#[test]
fn charges_near_the_end_of_the_numbers() {
    let mut d = Desk::new(SIZE, Limits::DEFAULT);
    let huge = [1, 2].map(|id| sized(node(id), [1e12, 1e12]));
    let nodes = [huge[0], huge[1], node(3)];
    for n in &huge {
        assert!(plan(n).bytes() > u64::MAX / 2, "two do not fit in a u64");
    }
    let decisions = decided(&d.shadows, &nodes);
    let shown = d.show(&nodes, "two huge ones behind a small one");
    let items: Vec<bool> = shown.items.iter().map(Option::is_some).collect();
    assert_eq!(items, [false, false, true]);
    assert_eq!(d.shadows.bytes(), plan(&nodes[2]).bytes());

    let work = shown.work(&nodes, &decisions);
    let mut costs = Costs::default();
    let mut frame = Reported(Report { decisions, work }, Untimed::default());
    costs.frame(&mut frame, |_| Ok::<_, String>(())).unwrap();
    let text = costs.text();
    for part in [
        "charged 0 px, 0 passes, 18446744073709.55 MB; ",
        "the shadow of card 1 left out: its size; ",
        "the shadow of card 2 left out: its size; ",
    ] {
        assert!(text.contains(part), "{text:?} lacks {part:?}");
    }
}
