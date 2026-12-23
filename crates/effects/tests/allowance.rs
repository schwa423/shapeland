// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which effects are drawn: design/022, section 1, "Depth", "Allowances"
//! and "The fallback is the server's".
//!
//! Where the design does not say which of two effects of one session goes
//! first (an inner effect of a front node or an outer one of a back node),
//! or how a mix of named and unnamed shares passes slack, no test asks.

mod common;

use std::collections::BTreeMap;

use common::Rng;
use shapeland_effects::{
    Allowance, Conditions, Decisions, EffectEntry, Entry, Limits, NodeId, Reason, SessionId,
    SessionUse, ShadowEntry, Share, Verdict, ViewportEntry, decide,
};

const ROOT: SessionId = SessionId(0);
/// A display whose area is 1000 bytes, so that it has 6000.
const DISPLAY: [u32; 2] = [25, 10];
const BYTES: u64 = 6000;
const NORMAL: Conditions = Conditions {
    image_item: true,
    omits_effects: false,
};

fn effect(node: u64, bytes: u64, inside: Vec<Entry>) -> Entry {
    Entry::Effect(EffectEntry {
        node: NodeId(node),
        backdrop: false,
        honoured: true,
        bytes,
        inside,
    })
}

fn backdrop(node: u64) -> Entry {
    Entry::Effect(EffectEntry {
        node: NodeId(node),
        backdrop: true,
        honoured: true,
        bytes: 1,
        inside: Vec::new(),
    })
}

fn shadow(node: u64, bytes: u64) -> Entry {
    Entry::Shadow(ShadowEntry {
        node: NodeId(node),
        bytes,
    })
}

fn app(session: u64, share: Share, inside: Vec<Entry>) -> Entry {
    Entry::Viewport(ViewportEntry {
        session: SessionId(session),
        share,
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
    decide(ROOT, scene, DISPLAY, NORMAL, &Limits::DEFAULT)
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
#[ignore = "e4"]
fn depth_is_counted_across_sessions() {
    let deep = |inner: Vec<Entry>| {
        vec![effect(
            1,
            1,
            vec![effect(
                2,
                1,
                vec![app(1, Share::default(), vec![effect(3, 1, inner)])],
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

    let shallow = Limits {
        depth: 2,
        ..Limits::DEFAULT
    };
    let d = decide(ROOT, &deep(Vec::new()), DISPLAY, NORMAL, &shallow);
    assert_eq!(drawn(&d), [1, 2]);
}

/// The other reasons to fall back.
///
/// Mutations: any one of the three conditions not read; a transform not
/// honoured that takes what is inside with it.
#[test]
#[ignore = "e4"]
fn transform_capture_and_renderer_fall_back() {
    let turned = Entry::Effect(EffectEntry {
        node: NodeId(1),
        backdrop: false,
        honoured: false,
        bytes: 1,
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
    let d = decide(ROOT, &scene, DISPLAY, capture, &Limits::DEFAULT);
    assert_eq!(verdict(&d, 1), Verdict::FallsBack(Reason::Capture));

    let scene = [effect(1, 1, Vec::new()), shadow(2, 1)];
    let bare = Conditions {
        image_item: false,
        ..NORMAL
    };
    let d = decide(ROOT, &scene, DISPLAY, bare, &Limits::DEFAULT);
    for node in [1, 2] {
        assert_eq!(verdict(&d, node), Verdict::FallsBack(Reason::Renderer));
    }
}

/// A session over its allowance keeps its front-most effects.
///
/// Mutations: entries served back to front; 16 as 15 or 17; the display
/// area at one byte a pixel.
#[test]
#[ignore = "e4"]
fn the_front_most_are_kept() {
    let d = run(&effects(1, 20, 1));
    assert_eq!(drawn(&d), (5..=20).collect::<Vec<_>>());
    assert_eq!(verdict(&d, 4), Verdict::FallsBack(Reason::Allowance));

    // Three of 2000 bytes fill the display's 6000; a byte more does not fit.
    assert_eq!(drawn(&run(&effects(1, 5, 2000))), [3, 4, 5]);
    assert_eq!(drawn(&run(&effects(1, 5, 2001))), [4, 5]);
}

/// Shadows spend bytes, and no effect's place.
///
/// Mutations: a shadow counted as an effect; a shadow's bytes not counted.
#[test]
#[ignore = "e4"]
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
#[ignore = "e4"]
fn bytes_go_from_the_outside_in() {
    let scene = [effect(1, 4000, effects(2, 1, 3000))];
    assert_eq!(drawn(&run(&scene)), [1]);
}

/// A session comes before those it embeds, wherever they are in z-order.
///
/// Mutation: children served in z-order with the session's own.
#[test]
#[ignore = "e4"]
fn the_embedder_is_served_first() {
    let mut scene = effects(1, 10, 1);
    scene.push(app(1, Share::default(), effects(100, 16, 1)));
    let d = run(&scene);
    let expected: Vec<u64> = (1..=10).chain(110..116).collect();
    assert_eq!(drawn(&d), expected);
}

/// One full-screen app in a shell that blurs nothing has all there is.
///
/// Mutation: a fixed part a child (Q5 (b)); sessions without effects
/// counted among the children.
#[test]
#[ignore = "e4"]
fn one_app_has_all_of_it() {
    let scene = [
        app(1, Share::default(), Vec::new()),
        app(2, Share::default(), effects(1, 16, BYTES / 16)),
        app(3, Share::default(), Vec::new()),
    ];
    assert_eq!(drawn(&run(&scene)).len(), 16);
}

/// What is left is split equally, and what a child cannot use goes to the
/// front-most that can.
///
/// Mutations: slack kept; slack to the back-most; slack split; the first
/// child served in full before the second.
#[test]
#[ignore = "e4"]
fn an_equal_split_with_slack_to_the_front_most() {
    let scene = |counts: [u64; 3]| -> Vec<Entry> {
        let children = counts.iter().enumerate();
        children
            .map(|(i, n)| {
                let i = i as u64 + 1;
                app(i, Share::default(), effects(100 * i, *n, 1))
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
#[ignore = "e4"]
fn bytes_are_split_too() {
    let scene = [
        app(1, Share::default(), effects(1, 2, 1500)),
        app(2, Share::default(), effects(11, 4, 1500)),
    ];
    assert_eq!(drawn(&run(&scene)), [1, 2, 13, 14]);
}

/// A session that asks for too much takes nothing from its siblings' equal
/// part, nor from its embedder.
///
/// Mutation: shares by demand.
#[test]
#[ignore = "e4"]
fn a_greedy_session_loses_only_its_own() {
    let scene = [
        effect(1, 1000, Vec::new()),
        app(1, Share::default(), effects(10, 5, 500)),
        app(2, Share::default(), effects(100, 40, 2400)),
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
#[ignore = "e4"]
fn named_shares() {
    let named = |effects| Share {
        effects: Some(effects),
        ..Share::default()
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
    check_shares(&scene, &d, &Limits::DEFAULT);

    // An embedder that holds 2 can hand on no more.
    let inner = vec![app(2, named(10), effects(200, 20, 1))];
    let scene = [app(1, named(2), inner)];
    assert_eq!(drawn(&run(&scene)), [218, 219]);
}

/// Backdrop regions pass by name only, at every viewport on the way.
///
/// Mutations: backdrops split equally like the rest; a name in an inner
/// viewport that needs none in the outer one; 4 as 5.
#[test]
#[ignore = "e4"]
fn backdrop_regions_pass_by_name() {
    let named = Share {
        backdrops: Some(1),
        ..Share::default()
    };
    let glass = |first: u64| -> Vec<Entry> { (first..first + 3).map(backdrop).collect() };

    let d = run(&(1..=6).map(backdrop).collect::<Vec<_>>());
    assert_eq!(drawn(&d), [3, 4, 5, 6]);
    assert!(drawn(&run(&[app(1, Share::default(), glass(1))])).is_empty());
    assert_eq!(drawn(&run(&[app(1, named, glass(1))])), [3]);
    let nested = |outer| [app(1, outer, vec![app(2, named, glass(1))])];
    assert!(drawn(&run(&nested(Share::default()))).is_empty());
    assert_eq!(drawn(&run(&nested(named))), [3]);
}

/// The scene as the tests read it: every effect's and shadow's session,
/// depth and cost, and every session's children.
#[derive(Default)]
struct Reading {
    /// Node to session, effect depth (0 for a shadow), honoured, cost.
    nodes: BTreeMap<u64, (u64, u32, bool, Allowance)>,
    /// Session to its children and what is named for it.
    children: BTreeMap<u64, Vec<u64>>,
    named: BTreeMap<u64, Share>,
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
                    let cost = Allowance {
                        effects: u32::from(!e.backdrop),
                        backdrops: u32::from(e.backdrop),
                        bytes: e.bytes,
                    };
                    let of = (session, depth + 1, e.honoured, cost);
                    self.nodes.insert(e.node.0, of);
                    self.read(&e.inside, session, depth + 1);
                }
                Entry::Shadow(s) => {
                    let cost = Allowance {
                        bytes: s.bytes,
                        ..Allowance::default()
                    };
                    self.nodes.insert(s.node.0, (session, 0, true, cost));
                }
                Entry::Viewport(v) => {
                    let of = v.session.0;
                    self.children.entry(session).or_default().push(of);
                    self.children.insert(of, Vec::new());
                    self.named.insert(of, v.share);
                    self.read(&v.inside, of, depth);
                }
            }
        }
    }
}

fn plus(a: Allowance, b: Allowance) -> Allowance {
    Allowance {
        effects: a.effects + b.effects,
        backdrops: a.backdrops + b.backdrops,
        bytes: a.bytes + b.bytes,
    }
}

fn within(a: Allowance, b: Allowance) -> bool {
    a.effects <= b.effects && a.backdrops <= b.backdrops && a.bytes <= b.bytes
}

/// What must hold of any scene's decisions: one verdict a node and one
/// record a session; depth; and at every session what its own nodes spend,
/// counted here, with what its children hold, within what it holds, which
/// is within what was named for it and, at the root, the display's.
fn check_shares(scene: &[Entry], d: &Decisions, limits: &Limits) {
    let r = Reading::of(scene);
    assert_eq!(d.nodes.len(), r.nodes.len());
    assert_eq!(d.sessions.len(), r.children.len());
    let mut spent: BTreeMap<u64, Allowance> = BTreeMap::new();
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
            Verdict::FallsBack(reason) => assert_eq!(reason, Reason::Allowance),
        }
    }
    let uses: BTreeMap<u64, &SessionUse> = d.sessions.iter().map(|u| (u.session.0, u)).collect();
    assert_eq!(uses.len(), d.sessions.len(), "a session is listed twice");
    for (session, children) in &r.children {
        let held = uses[session].held;
        let own = spent.get(session).copied().unwrap_or_default();
        // Whether a backdrop region also counts as an effect is not said.
        let reported = uses[session].own;
        assert_eq!(reported.bytes, own.bytes, "session {session}");
        assert_eq!(reported.backdrops, own.backdrops, "session {session}");
        assert!(reported.effects >= own.effects, "session {session}");
        let sum = children
            .iter()
            .fold(plus(Allowance::default(), reported), |sum, c| {
                plus(sum, uses[c].held)
            });
        assert!(within(sum, held), "session {session}: {sum:?} of {held:?}");
        if let Some(share) = r.named.get(session) {
            let most = Allowance {
                effects: share.effects.unwrap_or(u32::MAX),
                backdrops: share.backdrops.unwrap_or(0),
                bytes: share.bytes.unwrap_or(u64::MAX),
            };
            assert!(within(held, most), "session {session}: {held:?}");
        }
    }
    let display = Allowance {
        effects: limits.effects,
        backdrops: limits.backdrops,
        bytes: u64::from(limits.display_areas) * 1000,
    };
    assert!(within(uses[&ROOT.0].held, display));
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
                0 => Entry::Shadow(ShadowEntry { node, bytes }),
                1 | 2 => {
                    ids.1 += 1;
                    let session = SessionId(ids.1);
                    let mut share = Share::default();
                    if making.names {
                        share.effects = rng.one_in(3).then(|| rng.int(0, 20) as u32);
                        share.backdrops = rng.one_in(2).then(|| rng.int(0, 6) as u32);
                        share.bytes = rng.one_in(3).then(|| rng.int(0, 8000) as u64);
                    }
                    Entry::Viewport(ViewportEntry {
                        session,
                        share,
                        inside: inside(rng, left, ids),
                    })
                }
                _ => Entry::Effect(EffectEntry {
                    node,
                    backdrop: making.backdrops && rng.one_in(5),
                    honoured: !(making.turned && rng.one_in(8)),
                    bytes,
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
#[ignore = "e4"]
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
            Limits::DEFAULT
        } else {
            Limits {
                depth: rng.int(0, 7) as u32,
                effects: rng.int(0, 30) as u32,
                backdrops: rng.int(0, 6) as u32,
                display_areas: rng.int(0, 9) as u32,
                ..Limits::DEFAULT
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
#[ignore = "e4"]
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
            .fold(Allowance::default(), |sum, n| plus(sum, n.3));
        let shallow = r.nodes.values().all(|n| n.1 <= 4);
        if needs.effects > 16 || needs.bytes > BYTES || !shallow {
            continue;
        }
        fitted += 1;
        let d = run(&scene);
        assert_eq!(drawn(&d).len(), r.nodes.len(), "{scene:?}");
    }
    assert!(fitted > 400, "only {fitted} scenes fit");
}

/// Two levels of sessions with effects that cost no bytes, against the
/// division done by hand: the embedder's own, an equal part or less for
/// each child, and the rest from the front.
///
/// Mutation: any of those of the example tests above.
#[test]
#[ignore = "e4"]
fn counts_divide_as_by_hand() {
    let mut rng = Rng::new(0xe4_03);
    for _ in 0..2_000 {
        let own = rng.int(0, 19) as u64;
        let wants: Vec<u64> = (0..rng.int(1, 6)).map(|_| rng.int(0, 13) as u64).collect();
        let mut scene = effects(1, own, 0);
        for (i, n) in wants.iter().enumerate() {
            let i = i as u64 + 1;
            scene.push(app(i, Share::default(), effects(100 * i, *n, 0)));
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
