// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which effects are drawn: design/022, section 1, "Depth", "Allowances"
//! and "The fallback is the server's", as design/035 amends it: no count is
//! built in, so the limits here are named by the root or by an embedder, and
//! passes, one a node, are the count that is divided.
//!
//! Where the design is open, the rulings in `spinext/steps/e4-t.md` decide.
//! No test asks which of two effects of one session goes first, an inner
//! effect of a front node or an outer one of a back node, nor which of two
//! named shares is cut when both do not fit.

mod common;

use std::collections::BTreeMap;

use common::Rng;
use shapeland_effects::{
    Allowance, Amount, Charge, Conditions, CostLimits, Decisions, EffectEntry, Entry, Limits,
    NodeId, Reason, SessionId, SessionUse, ShadowEntry, Spent, Verdict, ViewportEntry, decide,
};

const ROOT: SessionId = SessionId(0);
/// A display whose area is 1000 bytes, so that it has 6000.
const DISPLAY: [u32; 2] = [25, 10];

/// Those of design/035 with 16 passes set by the root.
const LIMITS: Limits = Limits {
    passes: Some(16),
    ..Limits::DEFAULT
};
const BYTES: u64 = 6000;
const NORMAL: Conditions = Conditions {
    image_item: true,
    omits_effects: false,
};

/// An effect's charge: one pass, and no scratch.
fn one_pass(bytes: u64) -> Charge {
    Charge {
        area: 0,
        passes: 1,
        images: bytes,
        scratch: 0,
    }
}

/// A shadow's charge: images alone.
fn images(bytes: u64) -> Charge {
    Charge {
        images: bytes,
        ..Charge::default()
    }
}

fn effect(node: u64, bytes: u64, inside: Vec<Entry>) -> Entry {
    Entry::Effect(EffectEntry {
        node: NodeId(node),
        backdrop: false,
        honoured: true,
        within_size: true,
        charge: one_pass(bytes),
        inside,
    })
}

fn backdrop(node: u64) -> Entry {
    Entry::Effect(EffectEntry {
        node: NodeId(node),
        backdrop: true,
        honoured: true,
        within_size: true,
        charge: one_pass(1),
        inside: Vec::new(),
    })
}

fn shadow(node: u64, bytes: u64) -> Entry {
    Entry::Shadow(ShadowEntry {
        node: NodeId(node),
        within_size: true,
        charge: images(bytes),
    })
}

fn app(session: u64, limits: CostLimits, inside: Vec<Entry>) -> Entry {
    Entry::Viewport(ViewportEntry {
        session: SessionId(session),
        limits,
        inside,
    })
}

/// `count` effects side by side, back to front, nodes from `first`.
fn effects(first: u64, count: u64, bytes: u64) -> Vec<Entry> {
    (first..first + count)
        .map(|n| effect(n, bytes, Vec::new()))
        .collect()
}

fn run(scene: &[Entry]) -> Decisions {
    decide(ROOT, scene, DISPLAY, NORMAL, &LIMITS)
}

fn drawn(d: &Decisions) -> Vec<u64> {
    let mut nodes: Vec<u64> = d
        .nodes
        .iter()
        .filter(|(_, v)| *v == Verdict::Drawn)
        .map(|(n, _)| n.0)
        .collect();
    nodes.sort_unstable();
    nodes
}

fn verdict(d: &Decisions, node: u64) -> Verdict {
    let mut of = d.nodes.iter().filter(|(n, _)| n.0 == node);
    let (_, verdict) = of.next().expect("every node has a verdict");
    assert!(of.next().is_none(), "node {node} is decided twice");
    *verdict
}

/// Depth counts effect nodes on the path from the root, across sessions and
/// not other nodes; those too deep are the innermost.
///
/// Mutations: `<` for `<=`; the count started again at a viewport; shadows
/// counted; the outermost refused in place of the innermost.
#[test]
fn depth_is_counted_across_sessions() {
    let deep = |inner: Vec<Entry>| {
        vec![effect(
            1,
            1,
            vec![effect(
                2,
                1,
                vec![app(1, CostLimits::default(), vec![effect(3, 1, inner)])],
            )],
        )]
    };
    let d = run(&deep(vec![effect(4, 1, vec![shadow(5, 1)])]));
    assert_eq!(drawn(&d), [1, 2, 3, 4, 5]);

    let six = effect(4, 1, vec![effect(5, 1, effects(6, 1, 1)), shadow(7, 1)]);
    let d = run(&deep(vec![six]));
    assert_eq!(drawn(&d), [1, 2, 3, 4, 7]);
    for node in [5, 6] {
        assert_eq!(verdict(&d, node), Verdict::FallsBack(Reason::Depth));
    }

    let shallow = Limits { depth: 2, ..LIMITS };
    let d = decide(ROOT, &deep(Vec::new()), DISPLAY, NORMAL, &shallow);
    assert_eq!(drawn(&d), [1, 2]);
}

/// The other reasons to fall back.
///
/// Mutations: any one of the three conditions not read; a transform not
/// honoured that takes what is inside with it.
#[test]
fn transform_capture_and_renderer_fall_back() {
    let turned = Entry::Effect(EffectEntry {
        node: NodeId(1),
        backdrop: false,
        honoured: false,
        within_size: true,
        charge: one_pass(1),
        inside: effects(2, 1, 1),
    });
    let scene = [turned];
    let d = run(&scene);
    assert_eq!(verdict(&d, 1), Verdict::FallsBack(Reason::Transform));
    assert_eq!(verdict(&d, 2), Verdict::Drawn);

    let scene = effects(1, 1, 1);
    let capture = Conditions {
        omits_effects: true,
        ..NORMAL
    };
    let d = decide(ROOT, &scene, DISPLAY, capture, &LIMITS);
    assert_eq!(verdict(&d, 1), Verdict::FallsBack(Reason::Capture));

    let scene = [effect(1, 1, Vec::new()), shadow(2, 1)];
    let bare = Conditions {
        image_item: false,
        ..NORMAL
    };
    let d = decide(ROOT, &scene, DISPLAY, bare, &LIMITS);
    for node in [1, 2] {
        assert_eq!(verdict(&d, node), Verdict::FallsBack(Reason::Renderer));
    }
}

/// A session over a limit keeps its front-most effects.
///
/// Mutations: entries served back to front; a limit of 16 read as 15 or 17;
/// the display area at one byte a pixel.
#[test]
fn the_front_most_are_kept() {
    let d = run(&effects(1, 20, 1));
    assert_eq!(drawn(&d), (5..=20).collect::<Vec<_>>());
    let passes = Reason::Limit(Amount::Passes);
    assert_eq!(verdict(&d, 4), Verdict::FallsBack(passes));

    // Three of 2000 bytes fill the display's 6000; a byte more does not fit.
    assert_eq!(drawn(&run(&effects(1, 5, 2000))), [3, 4, 5]);
    assert_eq!(drawn(&run(&effects(1, 5, 2001))), [4, 5]);
}

/// Shadows spend bytes, and no effect's place.
///
/// Mutations: a shadow counted as an effect; a shadow's bytes not counted.
#[test]
fn shadows_spend_bytes_only() {
    let mut scene: Vec<Entry> = (1..=30).map(|n| shadow(n, 1)).collect();
    scene.extend(effects(31, 16, 1));
    assert_eq!(drawn(&run(&scene)).len(), 46);

    let scene = [effect(1, 3001, Vec::new()), shadow(2, 3000)];
    assert_eq!(drawn(&run(&scene)).len(), 1);
}

/// An enclosing effect is served before those inside it.
///
/// Mutation: the innermost first.
#[test]
fn bytes_go_from_the_outside_in() {
    let scene = [effect(1, 4000, effects(2, 1, 3000))];
    assert_eq!(drawn(&run(&scene)), [1]);
}

/// A session comes before those it embeds, wherever they are in z-order.
///
/// Mutation: children served in z-order with the session's own.
#[test]
fn the_embedder_is_served_first() {
    let mut scene = effects(1, 10, 1);
    scene.push(app(1, CostLimits::default(), effects(100, 16, 1)));
    let d = run(&scene);
    let expected: Vec<u64> = (1..=10).chain(110..116).collect();
    assert_eq!(drawn(&d), expected);
}

/// One full-screen app in a shell that blurs nothing has all there is.
///
/// Mutation: a fixed part a child (Q5 (b)); sessions without effects
/// counted among the children.
#[test]
fn one_app_has_all_of_it() {
    let scene = [
        app(1, CostLimits::default(), Vec::new()),
        app(2, CostLimits::default(), effects(1, 16, BYTES / 16)),
        app(3, CostLimits::default(), Vec::new()),
    ];
    assert_eq!(drawn(&run(&scene)).len(), 16);
}

/// What is left is split equally, and what a child cannot use goes to the
/// front-most that can.
///
/// Mutations: slack kept; slack to the back-most; slack split; the first
/// child served in full before the second.
#[test]
fn an_equal_split_with_slack_to_the_front_most() {
    let scene = |counts: [u64; 3]| -> Vec<Entry> {
        let children = counts.iter().enumerate();
        children
            .map(|(i, n)| {
                let i = i as u64 + 1;
                app(i, CostLimits::default(), effects(100 * i, *n, 1))
            })
            .collect()
    };
    let each = |counts: [u64; 3]| {
        let nodes = drawn(&run(&scene(counts)));
        [1, 2, 3].map(|i| nodes.iter().filter(|n| **n / 100 == i).count())
    };
    // Back to front. 16 among three: 5 each, the odd one to the front.
    assert_eq!(each([20, 20, 20]), [5, 5, 6]);
    // The front one leaves 3, the odd one is over: the middle has them.
    assert_eq!(each([20, 20, 2]), [5, 9, 2]);
    // The back one leaves 4: the front has them.
    assert_eq!(each([1, 20, 20]), [1, 5, 10]);
    // The front one wants 7 only: the rest reaches the middle.
    assert_eq!(each([1, 20, 7]), [1, 8, 7]);
    assert_eq!(each([4, 5, 7]), [4, 5, 7]);
    // A child without effects has no part.
    assert_eq!(each([0, 20, 20]), [0, 8, 8]);
}

/// Bytes are split in the same way.
///
/// Mutation: only counts divided.
#[test]
fn bytes_are_split_too() {
    let scene = [
        app(1, CostLimits::default(), effects(1, 2, 1500)),
        app(2, CostLimits::default(), effects(11, 4, 1500)),
    ];
    assert_eq!(drawn(&run(&scene)), [1, 2, 13, 14]);
}

/// A session that asks for too much takes nothing from its siblings' equal
/// part, nor from its embedder.
///
/// Mutation: shares by demand.
#[test]
fn a_greedy_session_loses_only_its_own() {
    let scene = [
        effect(1, 1000, Vec::new()),
        app(1, CostLimits::default(), effects(10, 5, 500)),
        app(2, CostLimits::default(), effects(100, 40, 2400)),
    ];
    let d = run(&scene);
    let kept = drawn(&d);
    assert!(kept.starts_with(&[1, 10, 11, 12, 13, 14]), "{kept:?}");
}

/// Named shares override the split; a child of a child divides its own.
///
/// Mutations: a name read as a least and not a most; a name that is not cut
/// to what its embedder holds.
#[test]
fn named_shares() {
    let named = |passes| CostLimits {
        passes: Some(passes),
        ..CostLimits::default()
    };
    let scene = [
        app(1, named(9), effects(100, 20, 1)),
        app(2, named(2), effects(200, 20, 1)),
    ];
    let d = run(&scene);
    let expected: Vec<u64> = (111..120).chain(218..220).collect();
    assert_eq!(drawn(&d), expected);

    // Names of 30 in a session that holds 16 and spends 3 itself.
    let mut scene = effects(1, 3, 1);
    scene.push(app(1, named(15), effects(100, 20, 1)));
    scene.push(app(2, named(15), effects(200, 20, 1)));
    let d = run(&scene);
    assert!(drawn(&d).starts_with(&[1, 2, 3]));
    assert!(drawn(&d).len() <= 16);
    check_shares(&scene, &d, &LIMITS);

    // An embedder that holds 2 can hand on no more.
    let inner = vec![app(2, named(10), effects(200, 20, 1))];
    let scene = [app(1, named(2), inner)];
    assert_eq!(drawn(&run(&scene)), [218, 219]);
}

/// Every backdrop region of the root session is drawn, with no limit named
/// and with 16 passes.
///
/// Mutations: a limit of one region, or of four, on a display.
#[test]
fn every_backdrop_region_by_default() {
    let scene = [backdrop(1), effect(2, 1, Vec::new()), backdrop(3)];
    let d = decide(ROOT, &scene, DISPLAY, NORMAL, &Limits::DEFAULT);
    assert_eq!(drawn(&d), [1, 2, 3]);
    assert_eq!(drawn(&run(&scene)), [1, 2, 3]);

    let many: Vec<Entry> = (1..=40).map(backdrop).collect();
    let d = decide(ROOT, &many, DISPLAY, NORMAL, &Limits::DEFAULT);
    assert_eq!(drawn(&d), (1..=40).collect::<Vec<_>>());
}

/// Backdrop regions pass by name only, at every viewport on the way.
///
/// Mutations: backdrops split equally like the rest; a name in an inner
/// viewport that needs none in the outer one; a name of 4 as 5.
#[test]
fn backdrop_regions_pass_by_name() {
    let named = CostLimits {
        backdrops: 1,
        ..CostLimits::default()
    };
    let glass = |first: u64| -> Vec<Entry> { (first..first + 3).map(backdrop).collect() };

    let four = CostLimits {
        backdrops: 4,
        ..named
    };
    let six = (1..=6).map(backdrop).collect();
    assert_eq!(drawn(&run(&[app(1, four, six)])), [3, 4, 5, 6]);
    assert!(drawn(&run(&[app(1, CostLimits::default(), glass(1))])).is_empty());
    assert_eq!(drawn(&run(&[app(1, named, glass(1))])), [3]);
    let nested = |outer| [app(1, outer, vec![app(2, named, glass(1))])];
    assert!(drawn(&run(&nested(CostLimits::default()))).is_empty());
    assert_eq!(drawn(&run(&nested(named))), [3]);
}

/// A named share is a most and not a reserve: what its session does not use
/// goes to the children without a name, of passes as of bytes.
///
/// Mutation: the whole name taken from what is left.
#[test]
fn what_a_name_does_not_use_goes_to_the_others() {
    let named = CostLimits {
        passes: Some(10),
        bytes: Some(4000),
        ..CostLimits::default()
    };
    // Wherever the named one is in z-order.
    let unnamed = |bytes| app(2, CostLimits::default(), effects(100, 20, bytes));
    for scene in [
        [app(1, named, effects(1, 2, 0)), unnamed(0)],
        [unnamed(0), app(1, named, effects(1, 2, 0))],
    ] {
        // 16 less the 2 used; as a reserve, 6.
        let expected: Vec<u64> = [1, 2].into_iter().chain(106..120).collect();
        assert_eq!(drawn(&run(&scene)), expected);
    }
    // 6000 bytes less the 1000 used hold ten of 500; as a reserve, four.
    let scene = [app(1, named, effects(1, 1, 1000)), unnamed(500)];
    let expected: Vec<u64> = [1].into_iter().chain(110..120).collect();
    assert_eq!(drawn(&run(&scene)), expected);
}

/// Names and equal parts of one resource, against the division done by hand:
/// each named child what it wants up to its name, then the others an equal
/// part of the rest or less, then what is over from the front.
///
/// Mutations: as above; the named children counted in the equal split.
#[test]
fn named_counts_divide_as_by_hand() {
    let mut rng = Rng::new(0xe4_04);
    let mut mixed = 0;
    for _ in 0..4_000 {
        let children: Vec<(u32, Option<u32>)> = (0..rng.int(2, 6))
            .map(|_| {
                let want = rng.int(0, 13) as u32;
                (want, rng.one_in(2).then(|| rng.int(0, 13) as u32))
            })
            .collect();
        let mut gets: Vec<u32> = children
            .iter()
            .map(|(want, name)| name.map_or(0, |n| n.min(*want)))
            .collect();
        // Which of the named is cut when they do not all fit is not said.
        let Some(left) = 16u32.checked_sub(gets.iter().sum()) else {
            continue;
        };
        let sharing = |c: &(u32, Option<u32>)| c.1.is_none() && c.0 > 0;
        let count = children.iter().filter(|c| sharing(c)).count() as u32;
        let part = left.checked_div(count).unwrap_or(0);
        let mut over = left;
        for (get, c) in gets.iter_mut().zip(&children).filter(|(_, c)| sharing(c)) {
            *get = part.min(c.0);
            over -= *get;
        }
        for (get, c) in (gets.iter_mut().zip(&children).rev()).filter(|(_, c)| sharing(c)) {
            let more = over.min(c.0 - *get);
            *get += more;
            over -= more;
        }
        mixed += u32::from(count > 0 && children.iter().any(|c| c.1 > Some(c.0)));

        let scene: Vec<Entry> = (1..)
            .zip(&children)
            .map(|(i, (want, name))| {
                let limits = CostLimits {
                    passes: name.map(u64::from),
                    ..CostLimits::default()
                };
                app(i, limits, effects(100 * i, u64::from(*want), 0))
            })
            .collect();
        let nodes = drawn(&run(&scene));
        for (i, get) in (1..).zip(&gets) {
            let of = nodes.iter().filter(|n| **n / 100 == i).count();
            assert_eq!(of, *get as usize, "child {i} of {children:?}");
        }
    }
    assert!(mixed > 500, "only {mixed} cases have a name with slack");
}

/// A backdrop blur is an effect: it spends passes as well as a backdrop
/// region, of a limit the root sets, in a session's need and under its name.
///
/// Mutation: a backdrop spends a backdrop region only.
#[test]
fn a_backdrop_counts_as_an_effect() {
    let mut scene = effects(1, 16, 0);
    scene.extend([backdrop(17), backdrop(18)]);
    let d = run(&scene);
    assert_eq!(drawn(&d), (3..=18).collect::<Vec<_>>());
    let own = d.sessions[0].own;
    assert_eq!((own.passes, own.backdrops), (16, 2));

    // The child with three backdrops needs three passes: 13 are left.
    let three = CostLimits {
        backdrops: 3,
        ..CostLimits::default()
    };
    let scene = [
        app(1, CostLimits::default(), effects(100, 20, 0)),
        app(2, three, (1..=3).map(backdrop).collect()),
    ];
    let expected: Vec<u64> = (1..=3).chain(107..120).collect();
    assert_eq!(drawn(&run(&scene)), expected);

    // A region without a pass to spend is of no use.
    let bare = CostLimits {
        passes: Some(0),
        ..three
    };
    let scene = [app(1, bare, vec![backdrop(1)])];
    assert!(drawn(&run(&scene)).is_empty());
}

/// A `ShapeShadow` is content: a capture that omits effects still draws it,
/// also where it is inside one of them.
///
/// Mutation: a shadow left out with the effects.
#[test]
fn a_capture_without_effects_has_its_shadows() {
    let scene = [
        shadow(1, 10),
        effect(2, 10, vec![shadow(3, 10)]),
        app(1, CostLimits::default(), vec![shadow(4, 10), backdrop(5)]),
    ];
    let capture = Conditions {
        omits_effects: true,
        ..NORMAL
    };
    let d = decide(ROOT, &scene, DISPLAY, capture, &LIMITS);
    assert_eq!(drawn(&d), [1, 3, 4]);
    for node in [2, 5] {
        assert_eq!(verdict(&d, node), Verdict::FallsBack(Reason::Capture));
    }
}

/// Charges as large as a charge can be do not wrap when they are added up:
/// they fall back, and the rest is served.
///
/// Mutation: needs or uses added in wrapping integers.
#[test]
fn a_charge_past_all_bytes_falls_back() {
    let huge = |first| effects(first, 3, u64::MAX);
    let mut scene = huge(1);
    scene.extend(effects(4, 1, 1000));
    let mut inside = effects(10, 2, 1000);
    inside.extend(huge(12));
    scene.push(app(1, CostLimits::default(), inside));
    scene.push(app(2, CostLimits::default(), effects(20, 1, 1000)));
    let d = run(&scene);
    assert_eq!(drawn(&d), [4, 10, 11, 20]);
    check_shares(&scene, &d, &LIMITS);
}

/// The scene as the tests read it: every effect's and shadow's session,
/// depth and cost, and every session's children.
#[derive(Default)]
struct Reading {
    /// Node to session, effect depth (0 for a shadow), honoured, cost.
    nodes: BTreeMap<u64, (u64, u32, bool, Spent)>,
    /// Session to its children and what is named for it.
    children: BTreeMap<u64, Vec<u64>>,
    named: BTreeMap<u64, CostLimits>,
}

impl Reading {
    fn of(scene: &[Entry]) -> Self {
        let mut r = Self::default();
        r.children.insert(ROOT.0, Vec::new());
        r.read(scene, ROOT.0, 0);
        r
    }

    fn read(&mut self, entries: &[Entry], session: u64, depth: u32) {
        for entry in entries {
            match entry {
                Entry::Effect(e) => {
                    let cost = Spent {
                        backdrops: u32::from(e.backdrop),
                        ..spent(e.charge)
                    };
                    let of = (session, depth + 1, e.honoured, cost);
                    self.nodes.insert(e.node.0, of);
                    self.read(&e.inside, session, depth + 1);
                }
                Entry::Shadow(s) => {
                    let of = (session, 0, true, spent(s.charge));
                    self.nodes.insert(s.node.0, of);
                }
                Entry::Viewport(v) => {
                    let of = v.session.0;
                    self.children.entry(session).or_default().push(of);
                    self.children.insert(of, Vec::new());
                    self.named.insert(of, v.limits);
                    self.read(&v.inside, of, depth);
                }
            }
        }
    }
}

/// The charge of a node of these tests, none of which has scratch.
fn spent(charge: Charge) -> Spent {
    assert_eq!(charge.scratch, 0);
    Spent {
        area: charge.area,
        passes: charge.passes,
        backdrops: 0,
        bytes: charge.images,
    }
}

fn plus(a: Spent, b: Spent) -> Spent {
    Spent {
        area: a.area + b.area,
        passes: a.passes + b.passes,
        backdrops: a.backdrops + b.backdrops,
        bytes: a.bytes + b.bytes,
    }
}

fn within(a: Spent, b: Allowance) -> bool {
    a.area <= b.area.unwrap_or(u64::MAX)
        && a.passes <= b.passes.unwrap_or(u64::MAX)
        && a.backdrops <= b.backdrops.unwrap_or(u32::MAX)
        && a.bytes <= b.bytes
}

/// What is held under `above`, as numbers to add up. Only where `above` has
/// no limit may it have none.
fn numbers(held: Allowance, above: Allowance) -> Spent {
    fn number<T: Default>(held: Option<T>, above: Option<T>) -> T {
        assert!(held.is_some() || above.is_none(), "a limit is shed");
        held.unwrap_or_default()
    }
    Spent {
        area: number(held.area, above.area),
        passes: number(held.passes, above.passes),
        backdrops: number(held.backdrops, above.backdrops),
        bytes: held.bytes,
    }
}

/// What must hold of any scene's decisions: one verdict a node and one
/// record a session; depth; and at every session what its own nodes spend,
/// counted here, with what its children hold, within what it holds, which
/// is within what was named for it and, at the root, the display's.
fn check_shares(scene: &[Entry], d: &Decisions, limits: &Limits) {
    let r = Reading::of(scene);
    assert_eq!(d.nodes.len(), r.nodes.len());
    assert_eq!(d.sessions.len(), r.children.len());
    let mut spent: BTreeMap<u64, Spent> = BTreeMap::new();
    for (&node, &(session, depth, honoured, cost)) in &r.nodes {
        match verdict(d, node) {
            Verdict::Drawn => {
                assert!(depth <= limits.depth, "node {node} at depth {depth}");
                assert!(honoured, "node {node} is not honoured");
                let sum = spent.entry(session).or_default();
                *sum = plus(*sum, cost);
            }
            Verdict::FallsBack(Reason::Depth) => assert!(depth > limits.depth),
            Verdict::FallsBack(Reason::Transform) => assert!(!honoured),
            Verdict::FallsBack(reason) => {
                assert!(matches!(reason, Reason::Memory | Reason::Limit(_)));
            }
        }
    }
    let uses: BTreeMap<u64, &SessionUse> = d.sessions.iter().map(|u| (u.session.0, u)).collect();
    assert_eq!(uses.len(), d.sessions.len(), "a session is listed twice");
    for (session, children) in &r.children {
        let held = uses[session].held;
        let own = spent.get(session).copied().unwrap_or_default();
        assert_eq!(uses[session].own, own, "session {session}");
        let sum = children
            .iter()
            .fold(own, |sum, c| plus(sum, numbers(uses[c].held, held)));
        assert!(within(sum, held), "session {session}: {sum:?} of {held:?}");
        if let Some(named) = r.named.get(session) {
            let most = Allowance {
                area: named.area,
                passes: named.passes,
                backdrops: Some(named.backdrops),
                bytes: named.bytes.unwrap_or(u64::MAX),
            };
            let held = numbers(held, most);
            assert!(within(held, most), "session {session}: {held:?}");
        }
    }
    let display = Allowance {
        area: limits.area,
        passes: limits.passes,
        backdrops: None,
        bytes: u64::from(limits.display_areas) * 1000,
    };
    assert!(within(numbers(uses[&ROOT.0].held, display), display));
}

/// How a random scene is drawn.
struct Making {
    /// The most a node is charged.
    bytes: i32,
    names: bool,
    backdrops: bool,
    turned: bool,
}

/// A random scene of about `size` entries.
fn random_scene(rng: &mut Rng, size: i32, making: &Making) -> Vec<Entry> {
    fn fill(
        rng: &mut Rng,
        left: &mut i32,
        ids: &mut (u64, u64),
        making: &Making,
        nesting: u32,
    ) -> Vec<Entry> {
        let mut entries = Vec::new();
        while *left > 0 && !rng.one_in(4) {
            *left -= 1;
            ids.0 += 1;
            let node = NodeId(ids.0);
            let bytes = rng.int(0, making.bytes + 1) as u64;
            let inside = |rng: &mut Rng, left: &mut i32, ids: &mut (u64, u64)| {
                if nesting < 12 {
                    fill(rng, left, ids, making, nesting + 1)
                } else {
                    Vec::new()
                }
            };
            entries.push(match rng.int(0, 6) {
                0 => shadow(node.0, bytes),
                1 | 2 => {
                    ids.1 += 1;
                    let session = SessionId(ids.1);
                    let mut limits = CostLimits::default();
                    if making.names {
                        limits.passes = rng.one_in(3).then(|| rng.int(0, 20) as u64);
                        if rng.one_in(2) {
                            limits.backdrops = rng.int(0, 6) as u32;
                        }
                        limits.bytes = rng.one_in(3).then(|| rng.int(0, 8000) as u64);
                    }
                    Entry::Viewport(ViewportEntry {
                        session,
                        limits,
                        inside: inside(rng, left, ids),
                    })
                }
                _ => Entry::Effect(EffectEntry {
                    node,
                    backdrop: making.backdrops && rng.one_in(5),
                    honoured: !(making.turned && rng.one_in(8)),
                    within_size: true,
                    charge: one_pass(bytes),
                    inside: inside(rng, left, ids),
                }),
            });
        }
        entries
    }
    let mut left = size;
    let mut ids = (0, 0);
    let mut scene = Vec::new();
    while left > 0 {
        scene.extend(fill(rng, &mut left, &mut ids, making, 0));
    }
    scene
}

/// Shares never sum past an allowance, whatever the scene; the same scene
/// gives the same answer.
///
/// Mutations: a named share not cut to what is left; slack handed out twice;
/// the odd part of a division rounded up for every child; own use not taken
/// from what is split.
#[test]
fn shares_never_sum_past_an_allowance() {
    let mut rng = Rng::new(0xe4_01);
    for case in 0..3_000 {
        let making = Making {
            bytes: rng.pick(&[0, 10, 700, 5000]),
            names: rng.one_in(2),
            backdrops: rng.one_in(2),
            turned: rng.one_in(2),
        };
        let size = rng.int(1, 60);
        let scene = random_scene(&mut rng, size, &making);
        let limits = if rng.one_in(2) {
            LIMITS
        } else {
            Limits {
                depth: rng.int(0, 7) as u32,
                passes: Some(rng.int(0, 30) as u64),
                display_areas: rng.int(0, 9) as u32,
                ..LIMITS
            }
        };
        let d = decide(ROOT, &scene, DISPLAY, NORMAL, &limits);
        assert!(
            d == decide(ROOT, &scene, DISPLAY, NORMAL, &limits),
            "{case}"
        );
        check_shares(&scene, &d, &limits);
    }
}

/// With no share named, a scene that fits the display's allowance as a whole
/// is drawn as a whole, however it is divided among sessions.
///
/// Mutations: a child's need that leaves out its own children's; slack that
/// is not passed on; a session's part fixed before its embedder's use is
/// known.
#[test]
fn a_scene_that_fits_is_drawn_whole() {
    let mut rng = Rng::new(0xe4_02);
    let making = Making {
        bytes: 900,
        names: false,
        backdrops: false,
        turned: false,
    };
    let mut fitted = 0;
    for _ in 0..4_000 {
        let size = rng.int(1, 24);
        let scene = random_scene(&mut rng, size, &making);
        let r = Reading::of(&scene);
        let needs = r
            .nodes
            .values()
            .fold(Spent::default(), |sum, n| plus(sum, n.3));
        let shallow = r.nodes.values().all(|n| n.1 <= 4);
        if needs.passes > 16 || needs.bytes > BYTES || !shallow {
            continue;
        }
        fitted += 1;
        let d = run(&scene);
        assert_eq!(drawn(&d).len(), r.nodes.len(), "{scene:?}");
    }
    assert!(fitted > 400, "only {fitted} scenes fit");
}

/// Two levels of sessions with effects that cost a pass and no bytes,
/// against the division done by hand: the embedder's own, an equal part or
/// less for each child, and the rest from the front.
///
/// Mutation: any of those of the example tests above.
#[test]
fn counts_divide_as_by_hand() {
    let mut rng = Rng::new(0xe4_03);
    for _ in 0..2_000 {
        let own = rng.int(0, 19) as u64;
        let wants: Vec<u64> = (0..rng.int(1, 6)).map(|_| rng.int(0, 13) as u64).collect();
        let mut scene = effects(1, own, 0);
        for (i, n) in wants.iter().enumerate() {
            let i = i as u64 + 1;
            scene.push(app(i, CostLimits::default(), effects(100 * i, *n, 0)));
        }

        let left = 16 - own.min(16);
        let sharing = wants.iter().filter(|n| **n > 0).count() as u64;
        let part = left.checked_div(sharing).unwrap_or(0);
        let mut gets: Vec<u64> = wants.iter().map(|n| (*n).min(part)).collect();
        let mut over = left - gets.iter().sum::<u64>();
        for (get, want) in gets.iter_mut().zip(&wants).rev() {
            let more = over.min(want - *get);
            *get += more;
            over -= more;
        }

        let nodes = drawn(&run(&scene));
        for (i, get) in gets.iter().enumerate() {
            let of = nodes.iter().filter(|n| **n / 100 == i as u64 + 1).count();
            assert_eq!(of as u64, *get, "own {own}, wants {wants:?}, child {i}");
        }
    }
}
