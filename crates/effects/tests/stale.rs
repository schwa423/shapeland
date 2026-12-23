// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Nothing kept is drawn stale: the five cases of design/022, section 4,
//! each as a sequence of frames that is stale without the rule it tests,
//! and random sequences.
//!
//! `common::world` holds the world and two kinds of policy: a plain model
//! of the rules, which can lack one of them, and the crate's `Retention`.
//! The tests of the model are not ignored: they show that each sequence
//! does find what it is for.

mod common;

use common::world::{
    InnerCut, Item, Layer, Model, Naive, Policy, Source, Step, World, backdrop_layer, blur_layer,
};
use common::{Cell, Rng, cells_of, has, rect};
use shapeland_damage::PixelRect;
use shapeland_effects::{
    Draw, EffectFrame, Kernel, Level, NodeId, Reads, Regions, Retention, Slot,
};

/// The crate as a policy.
struct Crate(Retention);

impl Policy for Crate {
    fn regions(&self, frame: &EffectFrame) -> Regions {
        frame.regions()
    }

    fn frame(&mut self, slot: Slot, frame: &EffectFrame) -> Step {
        let work = self.0.frame(slot, frame);
        Step {
            input: cells_of(work.input),
            output: cells_of(work.output.into_iter().map(|t| t.0)),
            landing: cells_of(work.landing),
        }
    }

    fn drop_level(&mut self, slot: Slot, level: Level) {
        self.0.drop_level(slot, level);
    }

    fn holds(&self, slot: Slot, level: Level, cell: Cell) -> bool {
        let kept = self.0.kept(slot);
        match level {
            Level::Input => kept.input.is_some_and(|r| has(r, cell)),
            Level::Output => kept.output.is_some_and(|t| has(t.0, cell)),
        }
    }
}

/// A blur at the scale the design gives it: m is that of the smaller sigma
/// (the ruling on unequal sigmas in `spinext/steps/e4-t.md`).
fn blur(x: f64, y: f64) -> Kernel {
    let level = match x.min(y) {
        s if s < 5.0 => 0,
        s if s < 10.0 => 1,
        s if s < 20.0 => 2,
        s if s < 40.0 => 3,
        s => unimplemented!("no test uses sigma {s}"),
    };
    Kernel {
        sigma: [x, y],
        level,
    }
}

fn even(sigma: f64) -> Kernel {
    blur(sigma, sigma)
}

/// A sequence of frames.
struct Sequence {
    name: &'static str,
    world: fn() -> World,
    /// What changes before frame i, for i from 0 to `frames`.
    change: fn(usize, &mut World, &mut dyn Policy),
    frames: usize,
    /// The rule left out that makes it stale, and the frame that shows it.
    without: Naive,
    inner_cut: InnerCut,
    stale_at: usize,
}

impl Sequence {
    /// Which frames are stale under a policy.
    fn stale_frames(&self, policy: &mut dyn Policy, inner_cut: InnerCut) -> Vec<usize> {
        let mut world = (self.world)();
        world.inner_cut = inner_cut;
        (0..self.frames)
            .filter(|&i| {
                (self.change)(i, &mut world, policy);
                world.step(policy).is_err()
            })
            .collect()
    }

    fn assert_never_stale(&self) {
        let mut policy = Crate(Retention::new());
        let stale = self.stale_frames(&mut policy, InnerCut::Needed);
        assert!(stale.is_empty(), "{}: stale at {stale:?}", self.name);
    }
}

const DISPLAY: PixelRect = PixelRect::new(0, 0, 200, 8);

fn one_blur() -> World {
    let blur = blur_layer(1, rect(0, 0, 120, 8), [40, 0], even(20.0));
    World::new(DISPLAY, blur, None)
}

/// Made at sigma 20; hidden; sigma 5; an edit; sigma 20 again.
const A_PARAMETER_THAT_RETURNS: Sequence = Sequence {
    name: "a parameter that returns",
    world: one_blur,
    change: |i, w, _| match i {
        1 => {
            w.outer.frame.draw = Draw::Nothing;
            w.outer.frame.kernel = even(5.0);
        }
        2 => w.outer.edit(rect(60, 0, 61, 8), 99),
        3 => {
            w.outer.frame.draw = Draw::Effect;
            w.outer.frame.kernel = even(20.0);
        }
        _ => {}
    },
    frames: 4,
    without: Naive::GrowsWithCurrent,
    inner_cut: InnerCut::Needed,
    stale_at: 3,
};

/// Made; not drawn, one of four ways; changed; drawn again.
const fn undrawn_and_changed(
    name: &'static str,
    change: fn(usize, &mut World, &mut dyn Policy),
) -> Sequence {
    Sequence {
        name,
        world: one_blur,
        change,
        frames: 4,
        without: Naive::DeafUndrawn,
        inner_cut: InnerCut::Needed,
        stale_at: 3,
    }
}

const UNDRAWN_AND_CHANGED: [Sequence; 4] = [
    undrawn_and_changed("hidden and changed", |i, w, _| match i {
        1 => w.outer.frame.draw = Draw::Nothing,
        2 => w.outer.edit(rect(60, 0, 61, 8), 99),
        3 => w.outer.frame.draw = Draw::Effect,
        _ => {}
    }),
    undrawn_and_changed("scrolled off and changed", |i, w, _| match i {
        1 => w.outer.move_by([1000, 0]),
        2 => w.outer.edit(rect(60, 0, 61, 8), 99),
        3 => w.outer.move_by([-1000, 0]),
        _ => {}
    }),
    undrawn_and_changed("at opacity zero and changed", |i, w, _| match i {
        1 => w.outer.frame.opacity = 0.0,
        2 => w.outer.edit(rect(60, 0, 61, 8), 99),
        3 => w.outer.frame.opacity = 1.0,
        _ => {}
    }),
    undrawn_and_changed("fallen back and changed", |i, w, _| match i {
        1 => w.outer.frame.draw = Draw::Input,
        2 => w.outer.edit(rect(60, 0, 61, 8), 99),
        3 => w.outer.frame.draw = Draw::Effect,
        _ => {}
    }),
];

/// Made; hidden and changed; its input dropped; drawn again.
const DROPPED_AFTER_A_CHANGE: Sequence = Sequence {
    name: "the input dropped after a change",
    world: one_blur,
    change: |i, w, policy| match i {
        1 => {
            w.outer.frame.draw = Draw::Nothing;
            w.outer.edit(rect(60, 0, 61, 8), 99);
        }
        2 => {
            policy.drop_level(w.outer.slot(), Level::Input);
            w.outer.frame.draw = Draw::Effect;
        }
        _ => {}
    },
    frames: 3,
    without: Naive::OutputLearnsFromInput,
    inner_cut: InnerCut::Needed,
    stale_at: 2,
};

fn nested() -> World {
    let mut outer = blur_layer(1, rect(0, 0, 160, 8), [0, 0], even(5.0));
    outer.frame.clip = rect(0, 0, 60, 8);
    let mut inner = blur_layer(2, rect(0, 0, 80, 8), [40, 0], even(5.0));
    inner.frame.clip = rect(0, 0, 160, 8);
    World::new(DISPLAY, outer, Some(inner))
}

/// A blur in a blur in a clip, then scrolled under the clip.
const NESTED_CUT_THEN_SCROLLED: Sequence = Sequence {
    name: "nested, cut, then scrolled",
    world: nested,
    change: |i, w, _| {
        if i > 0 {
            w.outer.move_by([-12, 0]);
        }
    },
    frames: 4,
    without: Naive::No,
    inner_cut: InnerCut::Visible,
    stale_at: 3,
};

/// An effect falls back and returns, on the display.
const FALLBACK_TOGGLES: Sequence = Sequence {
    name: "fallback toggles on the display",
    world: one_blur,
    change: |i, w, _| match i {
        1 => w.outer.frame.draw = Draw::Input,
        2 => w.outer.frame.draw = Draw::Effect,
        _ => {}
    },
    frames: 3,
    without: Naive::SilentToggle,
    inner_cut: InnerCut::Needed,
    stale_at: 1,
};

/// The same inside an enclosing effect, whose input it lands in.
const FALLBACK_TOGGLES_INSIDE: Sequence = Sequence {
    name: "fallback toggles inside an effect",
    world: nested,
    change: |i, w, _| {
        let inner = w.inner.as_mut().expect("the world has an inner effect");
        match i {
            1 => inner.frame.draw = Draw::Input,
            2 => inner.frame.draw = Draw::Effect,
            _ => {}
        }
    },
    ..FALLBACK_TOGGLES
};

fn glass() -> World {
    let item = |node, x0, x1| Item {
        node: NodeId(node),
        at: rect(x0, 0, x1, 8),
        colour: node,
    };
    let items = vec![item(10, 0, 200), item(11, 60, 110), item(12, 90, 140)];
    let region = rect(70, 0, 130, 8);
    let layer = backdrop_layer(1, region, even(5.0), items, 1);
    World::new(DISPLAY, layer, None)
}

/// Moves the root of the backdrop in `glass`.
fn set_root(w: &mut World, to: usize, granted: u32) {
    if let Source::Beneath { root, .. } = &mut w.outer.source {
        *root = to;
    }
    if let Reads::Backdrop(b) = &mut w.outer.frame.reads {
        b.root = NodeId(1000 + to as u64);
        b.grant = granted;
    }
}

const fn backdrop_changes(
    name: &'static str,
    change: fn(usize, &mut World, &mut dyn Policy),
) -> Sequence {
    Sequence {
        name,
        world: glass,
        change,
        frames: 3,
        without: Naive::BackdropAsSubtree,
        inner_cut: InnerCut::Needed,
        stale_at: 1,
    }
}

/// What a backdrop reads changes, though no item beneath does. The world
/// reports no damage for any of these: the record of what was read is what
/// is tested.
const BACKDROP_CHANGES: [Sequence; 5] = [
    // As when an ancestor's opacity leaves full.
    backdrop_changes("a backdrop's root moves in", |i, w, _| {
        if i == 1 {
            set_root(w, 2, 0);
        }
    }),
    backdrop_changes("a backdrop's grant lets it read on", |i, w, _| {
        if i == 1 {
            set_root(w, 0, 1);
        }
    }),
    backdrop_changes("a backdrop's clip changes", |i, w, _| {
        if i == 1
            && let Reads::Backdrop(b) = &mut w.outer.frame.reads
        {
            b.clip.1 += 1;
        }
    }),
    backdrop_changes("the order beneath a backdrop changes", |i, w, _| {
        if i == 1
            && let Source::Beneath { items, .. } = &mut w.outer.source
        {
            items.swap(1, 2);
        }
    }),
    backdrop_changes("a backdrop moves by whole pixels", |i, w, _| {
        if i == 1 {
            w.outer.move_by([-9, 0]);
        }
    }),
];

fn all_sequences() -> Vec<Sequence> {
    let mut all = vec![
        A_PARAMETER_THAT_RETURNS,
        DROPPED_AFTER_A_CHANGE,
        NESTED_CUT_THEN_SCROLLED,
        FALLBACK_TOGGLES,
        FALLBACK_TOGGLES_INSIDE,
    ];
    all.extend(UNDRAWN_AND_CHANGED);
    all.extend(BACKDROP_CHANGES);
    all
}

/// Each sequence is stale, at the frame it names, when the rule it is for
/// is left out, and never with all the rules.
#[test]
fn every_sequence_is_stale_without_its_rule() {
    for s in all_sequences() {
        let right = s.stale_frames(&mut Model::new(Naive::No), InnerCut::Needed);
        assert!(
            right.is_empty(),
            "{}: the model is stale: {right:?}",
            s.name
        );
        let naive = s.stale_frames(&mut Model::new(s.without), s.inner_cut);
        assert!(
            naive.contains(&s.stale_at),
            "{}: stale at {naive:?} only",
            s.name
        );
    }
}

/// Mutations: `Retention` grows damage with the frame's kernel; damage
/// forgotten when the kernel differs from the output's.
#[test]
fn a_parameter_that_returns() {
    A_PARAMETER_THAT_RETURNS.assert_never_stale();
}

/// Mutations: `Retention::frame` returns before it records damage when the
/// effect is not drawn, for each of the four ways; an input that takes its
/// output's pending damage with it when dropped.
#[test]
fn hidden_and_changed() {
    for s in UNDRAWN_AND_CHANGED {
        s.assert_never_stale();
    }
    DROPPED_AFTER_A_CHANGE.assert_never_stale();
}

/// Mutations: `Regions::input` not grown by the reach; a level's region
/// recorded as the union with what was not made.
#[test]
fn nested_cut_then_scrolled() {
    NESTED_CUT_THEN_SCROLLED.assert_never_stale();
}

/// Mutations: no landing when `draw` changes; the landing cut to `target`.
#[test]
fn fallback_toggling() {
    FALLBACK_TOGGLES.assert_never_stale();
    FALLBACK_TOGGLES_INSIDE.assert_never_stale();
}

/// Mutations: any one of a backdrop's root and beneath, clip, or place left
/// out of what a level records.
#[test]
fn a_backdrops_root_grant_clip_or_order_changing() {
    for s in BACKDROP_CHANGES {
        s.assert_never_stale();
    }
}

// Random sequences.

/// Exchanges the axes of a rect, or not.
fn turned(turn: bool, r: PixelRect) -> PixelRect {
    if turn {
        rect(r.y0, r.x0, r.y1, r.x1)
    } else {
        r
    }
}

fn random_kernel(rng: &mut Rng, turn: bool) -> Kernel {
    let [x, y] = rng.pick(&[
        [1.0, 0.0],
        [6.0, 0.0],
        [2.0, 1.0],
        [5.0, 5.0],
        [9.0, 6.0],
        [12.0, 10.0],
    ]);
    if turn { blur(y, x) } else { blur(x, y) }
}

/// Changes what any effect may: how it is drawn, its parameters, its place.
fn change_layer(rng: &mut Rng, l: &mut Layer, turn: bool, within: PixelRect) {
    match rng.int(0, 7) {
        0 | 1 => l.frame.draw = rng.pick(&[Draw::Effect, Draw::Effect, Draw::Input, Draw::Nothing]),
        2 => l.frame.kernel = random_kernel(rng, turn),
        3 => {
            let by = [rng.int(-15, 16), 0];
            l.move_by(if turn { [by[1], by[0]] } else { by });
        }
        4 => l.frame.clip = rng.rect_in(within),
        5 => l.frame.clip = within,
        _ => l.frame.opacity = rng.pick(&[0.0, 0.5, 1.0]),
    }
}

/// Changes one thing of a world.
fn random_change(rng: &mut Rng, w: &mut World, policy: &mut dyn Policy, turn: bool) {
    let display = w.display;
    let on_grid = turned(turn, rect(0, 0, 64, 8));
    let (layer, within) = match &mut w.inner {
        Some(inner) if rng.one_in(2) => (inner, on_grid),
        _ => (&mut w.outer, display),
    };
    match rng.int(0, 10) {
        0..=2 => match &layer.source {
            Source::Subtree(_) => {
                let at = rng.rect_in(on_grid);
                layer.edit(at, rng.bits());
            }
            Source::Beneath { items, .. } => {
                let index = rng.int(0, items.len() as i32) as usize;
                if rng.one_in(2) {
                    layer.recolour(index, rng.bits());
                } else {
                    layer.move_item(index, [rng.int(-9, 10), 0]);
                }
            }
        },
        3 => {
            let level = rng.pick(&[Level::Input, Level::Output]);
            policy.drop_level(layer.slot(), level);
        }
        4 => match rng.int(0, 3) {
            0 => layer.frame.fraction[0] = rng.pick(&[0.0, 0.5]),
            1 => layer.frame.target_scale = rng.pick(&[1.0, 2.0]),
            _ => layer.frame.linear[0] = rng.pick(&[1.0, 1.5]),
        },
        5 if matches!(layer.source, Source::Beneath { .. }) => {
            if let Source::Beneath { items, .. } = &mut layer.source {
                let (a, b) = (rng.int(0, 3) as usize, rng.int(0, 3) as usize);
                items.swap(a, b);
            }
            let (root, granted) = (rng.int(0, 3) as usize, rng.int(0, 2) as u32);
            set_root(w, root, granted);
        }
        _ => change_layer(rng, layer, turn, within),
    }
}

/// Changes one place in what a layer reads.
fn random_edit(rng: &mut Rng, layer: &mut Layer, at: PixelRect) {
    match &layer.source {
        Source::Subtree(_) => layer.edit(at, rng.bits()),
        Source::Beneath { items, .. } => {
            let index = rng.int(0, items.len() as i32) as usize;
            layer.recolour(index, rng.bits());
        }
    }
}

/// Three steps that chance alone almost never puts in a row: an effect
/// ceases to be drawn and takes other parameters, changes in one small
/// place, and returns to the parameters it had. They come on top of a
/// sequence's other changes, which may undo them.
struct Visit {
    first: usize,
    had: Option<Kernel>,
}

impl Visit {
    fn step(&mut self, i: usize, rng: &mut Rng, layer: &mut Layer, turn: bool) {
        if i == self.first {
            self.had = Some(layer.frame.kernel);
            layer.frame.kernel = random_kernel(rng, turn);
            layer.frame.draw = rng.pick(&[Draw::Input, Draw::Nothing]);
        } else if i == self.first + 1 {
            let x = rng.int(0, 60);
            random_edit(rng, layer, turned(turn, rect(x, 0, x + 4, 8)));
        } else if i == self.first + 2 {
            layer.frame.kernel = self.had.expect("the visit has begun");
            layer.frame.draw = Draw::Effect;
        }
    }
}

/// Runs seeded sequences and gives the seeds of those that go stale.
fn stale_seeds(
    policy: impl Fn() -> Box<dyn Policy>,
    seeds: std::ops::Range<u64>,
) -> impl Iterator<Item = u64> {
    seeds.filter(move |&seed| {
        let mut rng = Rng::new(seed);
        let glass = seed % 3 == 2;
        let turn = !glass && rng.one_in(3);
        let display = turned(turn, rect(0, 0, 72, 8));
        let mut world = if glass {
            let mut world = self::glass();
            world.display = display;
            world.outer.move_by([-50, 0]);
            world
        } else {
            let outer_kernel = random_kernel(&mut rng, turn);
            let inner_kernel = random_kernel(&mut rng, turn);
            let own = turned(turn, rect(0, 0, 64, 8));
            let outer = blur_layer(1, own, [0, 0], outer_kernel);
            let inner = (seed % 3 == 1).then(|| {
                let part = turned(turn, rect(0, 0, 24, 8));
                let at = if turn { [0, 20] } else { [20, 0] };
                let mut inner = blur_layer(2, part, at, inner_kernel);
                inner.frame.clip = own;
                inner
            });
            World::new(display, outer, inner)
        };
        let mut policy = policy();
        // One sequence in four has a visit; the others are chance alone.
        let mut visit = (seed % 4 == 3).then(|| Visit {
            first: rng.int(1, 11) as usize,
            had: None,
        });
        (0..14).any(|i| {
            if i > 0 {
                for _ in 0..rng.int(0, 4) {
                    random_change(&mut rng, &mut world, policy.as_mut(), turn);
                }
            }
            if let Some(visit) = &mut visit {
                visit.step(i, &mut rng, &mut world.outer, turn);
            }
            world.step(policy.as_mut()).is_err()
        })
    })
}

const SEEDS: std::ops::Range<u64> = 0..120;

/// The world and its model agree, and random sequences find most of what
/// the five cases are for.
#[test]
fn random_sequences_find_a_missing_rule() {
    let with = |naive| stale_seeds(move || Box::new(Model::new(naive)), SEEDS);
    let wrong: Vec<u64> = with(Naive::No).collect();
    assert!(wrong.is_empty(), "the model is stale: {wrong:?}");
    for naive in [
        Naive::GrowsWithCurrent,
        Naive::DeafUndrawn,
        Naive::OutputLearnsFromInput,
        Naive::SilentToggle,
        Naive::BackdropAsSubtree,
    ] {
        assert!(with(naive).next().is_some(), "{naive:?} is never found");
    }
}

/// Mutations: a level kept through a change of scale or fraction; the
/// landing cut to `target`; the landing of a move without the old place;
/// the first rect of the damage only.
#[test]
fn random_sequences_are_never_stale() {
    // An unoptimized build takes about nine times as long a seed.
    let seeds = if cfg!(debug_assertions) {
        0..80
    } else {
        0..400
    };
    let stale: Vec<u64> = stale_seeds(|| Box::new(Crate(Retention::new())), seeds).collect();
    assert!(stale.is_empty(), "stale for seeds {stale:?}");
}
