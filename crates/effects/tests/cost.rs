// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every effect is drawn unless a stated limit says otherwise, one that is
//! not is listed, and each session is told of its own: design/035,
//! sections 1 to 3 and 5.
//!
//! Where the design is open, the rulings in `spinext/steps/c1.md` decide.

mod common;
mod costs;

use std::collections::BTreeMap;

use common::Rng;
use costs::{
    AMOUNTS, DISPLAY, Making, NONE, NORMAL, ROOT, Reading, app, blur, blurs, charge, drawn, glass,
    name, panel, part, random_scene, refusal, run, shadow, short, used,
};
use shapeland_effects::{
    Allowance, Amount, Charge, Conditions, CostLimits, Decisions, EffectEntry, Entry, FrameCost,
    Limits, NodeCost, NodeId, NodeWork, PassSeconds, Reason, SessionId, SessionReport, ShadowEntry,
    Spent, Timed, Times, Verdict, ViewportCost, decide, tell,
};

const PASSES: Reason = Reason::Limit(Amount::Passes);

/// The amount that a reason names.
fn amount(reason: Reason) -> Option<Amount> {
    match reason {
        Reason::Memory => Some(Amount::Bytes),
        Reason::Limit(amount) => Some(amount),
        _ => None,
    }
}

/// Of what is left or held, one amount; `None` is no limit.
fn room(of: Allowance, amount: Amount) -> Option<u64> {
    match amount {
        Amount::Area => of.area,
        Amount::Passes => of.passes,
        Amount::Backdrops => of.backdrops.map(u64::from),
        Amount::Bytes => Some(of.bytes),
    }
}

fn verdicts(d: &Decisions) -> BTreeMap<u64, Verdict> {
    let all: BTreeMap<u64, Verdict> = d.nodes.iter().map(|(n, v)| (n.0, *v)).collect();
    assert_eq!(all.len(), d.nodes.len(), "a node is decided twice");
    all
}

fn report(reports: &[SessionReport], session: u64) -> &SessionReport {
    let mut of = reports.iter().filter(|r| r.session.0 == session);
    let report = of.next().expect("every session is told");
    assert!(of.next().is_none(), "session {session} is told twice");
    report
}

/// With no caller's limit and bytes to spare, every honoured effect within
/// depth and size is drawn, however many, however large and in whichever
/// session. Backdrop regions are granted at every viewport.
///
/// Mutations: 16 effects, or any count of backdrop regions, as a built-in
/// limit; the area or the passes limited where none is named; the default
/// of a caller's limit as 0.
#[test]
fn without_a_callers_limit_all_are_drawn() {
    let mut rng = Rng::new(0xc1_02);
    let (mut many, mut glasses) = (0, 0);
    for case in 0..1_500 {
        let making = Making {
            most: charge(30_000_000, 8, 5_000, 5_000),
            granted: 1_000,
            names: false,
            odd: rng.one_in(2),
        };
        let size = rng.int(1, 120);
        let scene = random_scene(&mut rng, size, &making);
        let d = decide(ROOT, &scene, [3840, 2160], NORMAL, &Limits::DEFAULT);
        let r = Reading::of(&scene);
        let verdicts = verdicts(&d);
        assert_eq!(verdicts.len(), r.nodes.len());
        for (node, read) in &r.nodes {
            let can = read.depth <= 4 && read.honoured && read.within_size;
            let is_drawn = verdicts[node] == Verdict::Drawn;
            assert_eq!(is_drawn, can, "{case}: {node}, {read:?}");
        }
        let all = r.sum(|n, _| verdicts[&n] == Verdict::Drawn);
        let effects = |n: &&u64| !r.nodes[*n].is_shadow && verdicts[*n] == Verdict::Drawn;
        many += u32::from(r.nodes.keys().filter(effects).count() > 16);
        glasses += u32::from(all.backdrops > 4);
    }
    assert!(many > 200, "only {many} scenes with more than 16 effects");
    assert!(glasses > 200, "only {glasses} with more than 4 panels");
}

/// What the root holds: its own limits, the display's bytes, and no count
/// of backdrop regions.
///
/// Mutations: a limit the root does not set as 0; one it sets not read.
#[test]
fn what_the_root_holds() {
    let root = |area, passes, bytes| Allowance {
        area,
        passes,
        backdrops: None,
        bytes,
    };
    assert_eq!(used(&run(&[]), 0).held, root(None, None, 6000));
    let limits = Limits {
        area: Some(900),
        passes: Some(16),
        ..Limits::DEFAULT
    };
    let scene = [glass(1, charge(300, 5, 1000, 500))];
    let d = decide(ROOT, &scene, DISPLAY, NORMAL, &limits);
    let of = used(&d, 0);
    assert_eq!(of.held, root(Some(900), Some(16), 6000));
    assert_eq!(of.left, root(Some(600), Some(11), 4500));
    let own = Spent {
        area: 300,
        passes: 5,
        backdrops: 1,
        bytes: 1500,
    };
    assert_eq!(of.own, own);
}

/// The root's limits on its own display, each apart and to the unit.
///
/// By hand: 3 of 5 fit in an area of 300 at 100 each and in 12 passes at 4;
/// under one less, 2.
///
/// Mutations: area and passes exchanged; `<` for `<=`; the reason of another
/// amount.
#[test]
fn a_limit_on_ones_own_display() {
    let scene = blurs(1, 5, charge(100, 4, 10, 10));
    let with = |area, passes| {
        let limits = Limits {
            area,
            passes,
            ..Limits::DEFAULT
        };
        decide(ROOT, &scene, DISPLAY, NORMAL, &limits)
    };
    assert_eq!(drawn(&with(None, None)), [1, 2, 3, 4, 5]);

    let area = Reason::Limit(Amount::Area);
    assert_eq!(drawn(&with(Some(300), None)), [3, 4, 5]);
    let d = with(Some(299), None);
    assert_eq!(drawn(&d), [4, 5]);
    for node in 1..=3 {
        assert_eq!(refusal(&d, node).reason, area);
        assert_eq!(refusal(&d, node).short, short(100, 99));
    }

    assert_eq!(drawn(&with(None, Some(12))), [3, 4, 5]);
    let d = with(None, Some(11));
    assert_eq!(drawn(&d), [4, 5]);
    for node in 1..=3 {
        assert_eq!(refusal(&d, node).reason, PASSES);
        assert_eq!(refusal(&d, node).short, short(4, 3));
    }
}

/// An effect that does not fit does not stop a smaller one behind it, and
/// each is listed with what was left at its turn.
///
/// By hand, an area of 1000 from the front: 600 fits; 500 needs more than
/// the 400 left; 300 fits; 200 needs more than the 100 left; 100 fits.
///
/// Mutations: serving ends at the first refusal; what is left at the end of
/// the frame listed for all; a refused effect's area taken from what is
/// left.
#[test]
fn a_smaller_one_behind_still_fits() {
    let scene: Vec<Entry> = [(1, 100), (2, 200), (3, 300), (4, 500), (5, 600)]
        .map(|(node, area)| blur(node, charge(area, 1, 0, 0), Vec::new()))
        .into();
    let limits = Limits {
        area: Some(1000),
        ..Limits::DEFAULT
    };
    let d = decide(ROOT, &scene, DISPLAY, NORMAL, &limits);
    assert_eq!(drawn(&d), [1, 3, 5]);
    assert_eq!(refusal(&d, 4).short, short(500, 400));
    assert_eq!(refusal(&d, 2).short, short(200, 100));
}

/// A client held to limits embeds a session of its own that names nothing.
///
/// By hand: the client has an area of 1000, 10 passes, 2000 bytes and a
/// backdrop region, and spends 300, 4 and 200 + 100 on a blur. So 700, 6 and
/// 1700 are left for the session inside it, which has eight blurs.
///
/// - Of an area of 50, one pass and 100 bytes with scratch of 50 each: all
///   eight need 400, 8 and 850. Six are drawn, for the passes.
/// - Of an area of 150: 600 for four, and 100 are left where 150 are
///   needed.
/// - Of 400 bytes with scratch of 100: 500, then 400 each, 1700 for four.
///
/// The client's sibling is without a limit, as the root is.
///
/// Mutations: an unnamed limit as none; an unnamed limit as the embedder's
/// whole, its own use not taken off; the limit also put on the sibling; an
/// inner name read in place of what is left.
#[test]
fn a_session_under_a_limited_one_is_limited() {
    let client = CostLimits {
        area: Some(1000),
        passes: Some(10),
        backdrops: 1,
        bytes: Some(2000),
    };
    let scene = |inner: CostLimits, each: Charge| {
        let mut inside = blurs(1, 1, charge(300, 4, 200, 100));
        inside.push(app(2, inner, blurs(11, 8, each)));
        [
            app(1, client, inside),
            app(3, NONE, blurs(101, 30, charge(10_000, 7, 10, 10))),
        ]
    };
    let inner = |d: &Decisions| -> Vec<u64> {
        let drawn = drawn(d);
        assert_eq!(drawn[0], 1, "the client's own comes first");
        assert_eq!(drawn[drawn.len() - 30..], (101..131).collect::<Vec<_>>());
        drawn[1..drawn.len() - 30].to_vec()
    };
    let left = Allowance {
        area: Some(700),
        passes: Some(6),
        backdrops: Some(1),
        bytes: 1700,
    };

    let by_passes = charge(50, 1, 100, 50);
    let d = run(&scene(NONE, by_passes));
    assert_eq!(used(&d, 1).left, left);
    assert_eq!(inner(&d), (13..=18).collect::<Vec<_>>());
    for node in [11, 12] {
        assert_eq!(refusal(&d, node).session, SessionId(2));
        assert_eq!(refusal(&d, node).reason, PASSES);
        assert_eq!(refusal(&d, node).short, short(1, 0));
    }

    let d = run(&scene(NONE, charge(150, 1, 100, 50)));
    assert_eq!(inner(&d), [15, 16, 17, 18]);
    assert_eq!(refusal(&d, 14).reason, Reason::Limit(Amount::Area));
    assert_eq!(refusal(&d, 14).short, short(150, 100));

    let d = run(&scene(NONE, charge(50, 1, 400, 100)));
    assert_eq!(inner(&d), [15, 16, 17, 18]);
    assert_eq!(amount(refusal(&d, 14).reason), Some(Amount::Bytes));
    assert_eq!(refusal(&d, 14).short, short(400, 0));

    // A name past what the client has left gives no more than that.
    let greedy = CostLimits {
        area: Some(1_000_000),
        passes: Some(50),
        backdrops: 9,
        bytes: Some(1_000_000),
    };
    let d = run(&scene(greedy, by_passes));
    assert_eq!(inner(&d), (13..=18).collect::<Vec<_>>());
}

/// The same for backdrop regions, which pass by name alone and are listed
/// when they do not.
///
/// Mutations: a backdrop region without a name not listed; one granted
/// twice, to the client and to the session inside it.
#[test]
fn a_backdrop_region_that_nobody_named() {
    let one = charge(10, 3, 10, 10);
    let named = CostLimits {
        backdrops: 1,
        ..NONE
    };
    let reason = Reason::Limit(Amount::Backdrops);

    let d = run(&[app(1, NONE, vec![glass(1, one)])]);
    assert_eq!(refusal(&d, 1).reason, reason);
    assert_eq!(refusal(&d, 1).short, short(1, 0));

    let inside = vec![glass(1, one), app(2, named, vec![glass(2, one)])];
    let d = run(&[app(1, named, inside)]);
    assert_eq!(drawn(&d), [1]);
    assert_eq!(refusal(&d, 2).reason, reason);
    assert_eq!(refusal(&d, 2).session, SessionId(2));
}

/// No escape, over random scenes: all that is drawn in a session and below
/// it is within what is named for it and, where nothing is, within what its
/// embedder has left; and no session is without a limit under one that has
/// it.
///
/// Mutations: those above; slack handed out twice; the scratch of a session
/// below left out of what its embedder has left.
#[test]
fn nobody_escapes_a_limit() {
    let mut rng = Rng::new(0xc1_03);
    let mut cut = 0;
    for case in 0..2_500 {
        let making = Making {
            most: charge(500, 6, 600, 900),
            granted: 0,
            names: true,
            odd: false,
        };
        let size = rng.int(1, 60);
        let scene = random_scene(&mut rng, size, &making);
        let limits = Limits {
            area: rng.one_in(3).then(|| rng.int(0, 5000) as u64),
            passes: rng.one_in(3).then(|| rng.int(0, 60) as u64),
            ..Limits::DEFAULT
        };
        let d = decide(ROOT, &scene, DISPLAY, NORMAL, &limits);
        let r = Reading::of(&scene);
        let verdicts = verdicts(&d);
        let is_drawn = |node: u64| verdicts[&node] == Verdict::Drawn;
        for (embedder, children) in &r.children {
            let left = used(&d, *embedder).left;
            for child in children {
                let below = r.within(*child);
                let spent = r.sum(|n, read| is_drawn(n) && below.contains(&read.session));
                let held = used(&d, *child).held;
                for a in AMOUNTS {
                    let spent = part(spent, a);
                    let what = format!("{case}: {a:?} of session {child}, {spent}");
                    let named = name(r.named[child], a);
                    assert!(spent <= named.unwrap_or(u64::MAX), "{what}, named");
                    let most = room(left, a);
                    assert!(spent <= most.unwrap_or(u64::MAX), "{what}, left");
                    let is_limited = named.is_some() || most.is_some();
                    assert_eq!(room(held, a).is_some(), is_limited, "{what}, held");
                    let own_left = room(used(&d, *child).left, a);
                    assert_eq!(own_left.is_some(), is_limited, "{what}, own left");
                }
            }
        }
        let all = r.sum(|n, _| is_drawn(n));
        assert!(all.area <= limits.area.unwrap_or(u64::MAX), "{case}");
        assert!(all.passes <= limits.passes.unwrap_or(u64::MAX), "{case}");
        assert!(all.bytes <= 6000, "{case}");
        cut += u32::from(d.refusals.iter().any(|r| r.session != ROOT));
    }
    assert!(cut > 500, "only {cut} scenes have a session cut short");
}

/// What is left under a limit is the limit less what the session spends, not
/// less what it needs: a session that has room can tell how much.
///
/// By hand: named 10 passes and spending 2, it has 8 left, though its
/// sibling without a name may then spend 14 of the display's 16. The
/// sibling, alone without a name, has those 14 less its 3.
///
/// Mutations: a limit cut to the need before what is left is told, which
/// tells 0 to every session that fits; a name taken as a reserve.
#[test]
fn what_is_left_under_a_limit_with_room() {
    let named = CostLimits {
        area: Some(500),
        passes: Some(10),
        backdrops: 3,
        bytes: Some(1000),
    };
    let one = charge(100, 1, 200, 50);
    let limits = Limits {
        passes: Some(16),
        ..Limits::DEFAULT
    };
    let mut first = blurs(1, 1, one);
    first.push(glass(2, one));
    let scene = [app(1, named, first), app(2, NONE, blurs(11, 3, one))];
    let d = decide(ROOT, &scene, DISPLAY, NORMAL, &limits);
    assert!(d.refusals.is_empty());
    let left = Allowance {
        area: Some(300),
        passes: Some(8),
        backdrops: Some(2),
        // 1000 less two images of 200 and one scratch of 50.
        bytes: 550,
    };
    assert_eq!(used(&d, 1).left, left);
    let left = used(&d, 2).left;
    assert_eq!((left.area, left.passes), (None, Some(11)));
    assert_eq!(left.backdrops, Some(0));
    // The first spends 450 of 6000 and this one 650.
    assert_eq!(left.bytes, 4900);
}

/// What each of several sessions without a name is told is left, of what
/// they divide.
///
/// By hand, of 12 passes among three, 4 each: the front one needs 1, the
/// middle one 6 and the back one 20. They take 1, 4 and 4, and 3 are over,
/// offered from the front. The middle one takes 2 of them, so of 4 + 3 it
/// has 1 left. The back one is offered the last: of 4 + 1 it has none left.
/// The front one, which needs less than its part, is told 4 less its 1.
///
/// Each can be had by the middle one, with 7, and no more, with 8.
///
/// Mutations: what a session is offered told as what it takes; the 3 told to
/// the back one too; nothing over told to anyone.
#[test]
fn what_is_left_of_an_equal_part_and_what_is_over() {
    let told = |[back, middle, front]: [u64; 3]| {
        let one = charge(0, 1, 0, 0);
        let scene = [
            app(1, NONE, blurs(100, back, one)),
            app(2, NONE, blurs(200, middle, one)),
            app(3, NONE, blurs(300, front, one)),
        ];
        let limits = Limits {
            passes: Some(12),
            ..Limits::DEFAULT
        };
        let d = decide(ROOT, &scene, DISPLAY, NORMAL, &limits);
        [1, 2, 3].map(|session| {
            let of = used(&d, session);
            (of.own.passes, of.left.passes.expect("a limit is set"))
        })
    };
    assert_eq!(told([20, 6, 1]), [(5, 0), (6, 1), (1, 3)]);
    assert_eq!(told([20, 7, 1]), [(4, 0), (7, 0), (1, 3)]);
    assert_eq!(told([20, 8, 1]), [(4, 0), (7, 0), (1, 3)]);
}

/// A session with nothing in it and without a name is told the part it would
/// have if it shared.
///
/// By hand, of 12 passes of which the root spends 2: the two siblings share
/// 10, and with a third there would be 3 each, and 1 over for the front-most.
/// So 3 are told, and at the back it has those 3 whatever it asks for. The
/// session inside it, empty too, is told the same 3. Alone it would be told
/// all 10.
///
/// Mutations: an empty session told 0, or all that is left, or the part of
/// those that share now; an empty one counted among those that share.
#[test]
fn what_is_left_for_a_session_with_nothing_in_it() {
    let one = charge(0, 1, 0, 0);
    let limits = Limits {
        passes: Some(12),
        ..Limits::DEFAULT
    };
    let run = |inside: Vec<Entry>, siblings: &[u64]| {
        let mut scene = blurs(1, 2, one);
        scene.push(app(1, NONE, vec![app(2, NONE, inside)]));
        for (id, count) in (3..).zip(siblings) {
            scene.push(app(id, NONE, blurs(100 * id, *count, one)));
        }
        decide(ROOT, &scene, DISPLAY, NORMAL, &limits)
    };
    let left = |d: &Decisions, session| used(d, session).left.passes;
    let own = |d: &Decisions| [2, 3, 4].map(|session| used(d, session).own.passes);

    let d = run(Vec::new(), &[8, 8]);
    assert_eq!([left(&d, 1), left(&d, 2)], [Some(3); 2]);
    assert_eq!(own(&d), [0, 5, 5]);
    for asked in [3, 20] {
        let d = run(blurs(10, asked, one), &[8, 8]);
        assert_eq!(own(&d), [3, 3, 4], "{asked} asked for");
    }

    let d = run(Vec::new(), &[]);
    assert_eq!([left(&d, 1), left(&d, 2)], [Some(10); 2]);
    let d = run(blurs(10, 11, one), &[]);
    assert_eq!(used(&d, 2).own.passes, 10);
}

/// What a session is told is left it can have: with nothing else changed, one
/// more node that needs all of it, of every amount at once, is drawn. Over
/// random scenes and every session in them, empty ones too.
///
/// A shadow takes that node's place, for depth leaves none out. Its area and
/// passes stand for those of an effect.
///
/// Mutations: any by which a session is told more than its embedder would
/// give it: what is over told to all, an empty session told the part of
/// those that share now, a name told whole that does not fit.
#[test]
fn what_is_left_can_be_had() {
    let mut rng = Rng::new(0xc1_08);
    let (mut asked, mut empty) = (0, 0);
    for case in 0..600 {
        let making = Making {
            most: charge(500, 6, 500, 800),
            granted: 1,
            names: rng.one_in(2),
            odd: false,
        };
        let size = rng.int(1, 40);
        let scene = random_scene(&mut rng, size, &making);
        let limits = Limits {
            area: rng.one_in(2).then(|| rng.int(0, 5000) as u64),
            passes: rng.one_in(2).then(|| rng.int(0, 60) as u64),
            ..Limits::DEFAULT
        };
        let told = decide(ROOT, &scene, DISPLAY, NORMAL, &limits);
        let r = Reading::of(&scene);
        for session in r.children.keys().copied() {
            let left = used(&told, session).left;
            let all = charge(
                left.area.unwrap_or(0),
                left.passes.unwrap_or(0),
                left.bytes,
                0,
            );
            let mut more = scene.clone();
            let node = 1_000_000;
            if session == ROOT.0 {
                more.push(shadow(node, all));
            } else {
                assert!(add(&mut more, session, &shadow(node, all)));
            }
            let d = decide(ROOT, &more, DISPLAY, NORMAL, &limits);
            let what = format!("{case}: {left:?} of session {session}");
            assert_eq!(verdicts(&d)[&node], Verdict::Drawn, "{what}");
            asked += u32::from(all.bytes() > 0);
            let is_empty = |read: &costs::Read| !r.within(session).contains(&read.session);
            empty += u32::from(r.nodes.values().all(is_empty));
        }
    }
    assert!(asked > 1_000, "only {asked} sessions have something left");
    assert!(empty > 200, "only {empty} sessions are empty");
}

/// Puts `entry` in front of all that is in `session`. Whether it is there.
fn add(entries: &mut [Entry], session: u64, entry: &Entry) -> bool {
    entries.iter_mut().any(|e| match e {
        Entry::Viewport(v) if v.session.0 == session => {
            v.inside.push(entry.clone());
            true
        }
        Entry::Viewport(v) => add(&mut v.inside, session, entry),
        Entry::Effect(e) => add(&mut e.inside, session, entry),
        Entry::Shadow(_) => false,
    })
}

/// Every reason that is not an amount, each listed with the node and its
/// session. What is inside an effect that falls back is still drawn, and a
/// shadow too large for an image is listed like an effect.
///
/// Mutations: a refusal decided before anything is served and not listed;
/// `Transform` for a size; a shadow's size not read; a refused node's
/// session taken for the root.
#[test]
fn the_other_reasons_are_listed() {
    let one = charge(10, 3, 10, 10);
    let effect = |node, honoured, within_size, inside| {
        Entry::Effect(EffectEntry {
            node: NodeId(node),
            backdrop: false,
            honoured,
            within_size,
            charge: one,
            inside,
        })
    };
    let large = Entry::Shadow(ShadowEntry {
        node: NodeId(4),
        within_size: false,
        charge: charge(0, 0, 10, 0),
    });
    let inside = vec![
        effect(1, false, true, blurs(2, 1, one)),
        effect(3, true, false, vec![large]),
        blur(5, one, Vec::new()),
    ];
    let scene = [app(7, NONE, inside)];
    let check = |d: &Decisions, want: &[(u64, Reason)]| {
        let listed: BTreeMap<u64, Reason> =
            d.refusals.iter().map(|r| (r.node.0, r.reason)).collect();
        assert_eq!(listed, want.iter().copied().collect());
        assert_eq!(d.refusals.len(), want.len());
        assert!(d.refusals.iter().all(|r| r.session == SessionId(7)));
        let verdicts = verdicts(d);
        for node in 1..=5 {
            let verdict = listed.get(&node).map(|r| Verdict::FallsBack(*r));
            assert_eq!(verdicts[&node], verdict.unwrap_or(Verdict::Drawn));
        }
    };
    let (turned, size) = (Reason::Transform, Reason::Size);
    check(&run(&scene), &[(1, turned), (3, size), (4, size)]);

    let shallow = Limits {
        depth: 1,
        ..Limits::DEFAULT
    };
    let d = decide(ROOT, &scene, DISPLAY, NORMAL, &shallow);
    check(&d, &[(1, turned), (2, Reason::Depth), (3, size), (4, size)]);

    let capture = Conditions {
        omits_effects: true,
        ..NORMAL
    };
    let d = decide(ROOT, &scene, DISPLAY, capture, &Limits::DEFAULT);
    let omitted = Reason::Capture;
    check(
        &d,
        &[
            (1, omitted),
            (2, omitted),
            (3, omitted),
            (4, size),
            (5, omitted),
        ],
    );

    let bare = Conditions {
        image_item: false,
        ..NORMAL
    };
    let d = decide(ROOT, &scene, DISPLAY, bare, &Limits::DEFAULT);
    check(&d, &[1, 2, 3, 4, 5].map(|node| (node, Reason::Renderer)));
}

/// Never quiet, over random scenes with every way to fall back: the list
/// holds each node drawn as a fallback once, with its verdict's reason and
/// its session, and no other node; the reason is true of it; and of an
/// amount, more was needed than was left, no less than its session has left
/// in the end.
///
/// Mutations: a refusal of one kind, or in an embedded session, not listed;
/// a drawn node listed; the figures of another node or another amount.
#[test]
fn no_fallback_is_quiet() {
    let mut rng = Rng::new(0xc1_04);
    let mut met: BTreeMap<Reason, u32> = BTreeMap::new();
    for case in 0..3_000 {
        let making = Making {
            most: charge(500, 6, 500, 800),
            granted: 2,
            names: rng.one_in(2),
            odd: rng.one_in(2),
        };
        let size = rng.int(1, 60);
        let scene = random_scene(&mut rng, size, &making);
        let limits = Limits {
            area: rng.one_in(3).then(|| rng.int(0, 5000) as u64),
            passes: rng.one_in(3).then(|| rng.int(0, 60) as u64),
            ..Limits::DEFAULT
        };
        let conditions = Conditions {
            image_item: !rng.one_in(20),
            omits_effects: rng.one_in(20),
        };
        let d = decide(ROOT, &scene, DISPLAY, conditions, &limits);
        let r = Reading::of(&scene);
        let verdicts = verdicts(&d);
        assert_eq!(verdicts.len(), r.nodes.len(), "{case}");
        for (node, read) in &r.nodes {
            let Verdict::FallsBack(reason) = verdicts[node] else {
                assert!(d.refusals.iter().all(|l| l.node.0 != *node), "{case}");
                continue;
            };
            let what = format!("{case}: node {node}, {reason:?}, {read:?}");
            *met.entry(reason).or_insert(0) += 1;
            let listed = refusal(&d, *node);
            assert_eq!(listed.reason, reason, "{what}");
            assert_eq!(listed.session.0, read.session, "{what}");
            assert_eq!(listed.short.is_some(), amount(reason).is_some(), "{what}");
            match reason {
                Reason::Depth => assert!(read.depth > 4, "{what}"),
                Reason::Transform => assert!(!read.honoured, "{what}"),
                Reason::Size => assert!(!read.within_size, "{what}"),
                Reason::Capture => {
                    assert!(conditions.omits_effects && !read.is_shadow, "{what}");
                }
                Reason::Renderer => assert!(!conditions.image_item, "{what}"),
                Reason::Memory | Reason::Limit(_) => {
                    let named = r.named.get(&read.session).and_then(|n| n.bytes);
                    let a = amount(reason).expect("an amount");
                    let figures = listed.short.expect("what was needed and left");
                    let Charge {
                        area,
                        passes,
                        images,
                        scratch,
                    } = read.charge;
                    let needed = match a {
                        Amount::Area => area..=area,
                        Amount::Passes => passes..=passes,
                        Amount::Backdrops => read.backdrop.into()..=read.backdrop.into(),
                        Amount::Bytes => images..=images + scratch,
                    };
                    assert!(needed.contains(&figures.needed), "{what}: {figures:?}");
                    assert!(figures.needed > figures.left, "{what}: {figures:?}");
                    let last = room(used(&d, read.session).left, a);
                    let last = last.expect("an amount that was spent has a limit");
                    assert!(figures.left >= last, "{what}: {figures:?}, {last}");
                    if a == Amount::Bytes && named.is_none() {
                        assert_eq!(reason, Reason::Memory, "{what}");
                    }
                }
            }
        }
        // Each is a node of the scene and was found above.
        let fallen = verdicts.values().filter(|v| **v != Verdict::Drawn);
        assert_eq!(fallen.count(), d.refusals.len(), "{case}");
    }
    for reason in [
        Reason::Depth,
        Reason::Memory,
        Reason::Limit(Amount::Area),
        PASSES,
        Reason::Limit(Amount::Backdrops),
        Reason::Limit(Amount::Bytes),
        Reason::Size,
        Reason::Transform,
        Reason::Capture,
        Reason::Renderer,
    ] {
        let count = met.get(&reason).copied().unwrap_or(0);
        assert!(count > 20, "{reason:?} is met {count} times");
    }
}

/// The verdicts, the reasons and the figures against a recount from the
/// front, for one session with its nodes side by side, where the order is
/// the design's.
///
/// Mutations: any in how an amount is spent; a reason whose amount did fit;
/// the figures of another amount than the reason's.
#[test]
fn a_list_as_recounted_by_hand() {
    let mut rng = Rng::new(0xc1_05);
    let mut refused = 0;
    for case in 0..4_000 {
        let named = CostLimits {
            area: rng.one_in(2).then(|| rng.int(0, 3000) as u64),
            passes: rng.one_in(2).then(|| rng.int(0, 40) as u64),
            backdrops: rng.int(0, 5) as u32,
            bytes: rng.one_in(2).then(|| rng.int(0, 6000) as u64),
        };
        let scene: Vec<Entry> = (1..=rng.int(1, 20) as u64)
            .map(|node| {
                let area = rng.int(0, 500) as u64;
                let images = rng.int(0, 900) as u64;
                let scratch = rng.int(0, 1200) as u64;
                let passes = rng.int(3, 9) as u64;
                match rng.int(0, 3) {
                    0 => shadow(node, charge(area, 0, images, 0)),
                    1 => glass(node, charge(area, passes, images, scratch)),
                    _ => blur(node, charge(area, passes, images, scratch), Vec::new()),
                }
            })
            .collect();
        let r = Reading::of(&scene);

        let mut left = [
            named.area.unwrap_or(u64::MAX),
            named.passes.unwrap_or(u64::MAX),
            u64::from(named.backdrops),
            named.bytes.unwrap_or(6000),
        ];
        let mut largest = 0;
        let mut over: BTreeMap<u64, BTreeMap<Amount, [u64; 2]>> = BTreeMap::new();
        for (node, read) in r.nodes.iter().rev() {
            let needs = [
                read.charge.area,
                read.charge.passes,
                u64::from(read.backdrop),
                read.charge.images + read.charge.scratch.saturating_sub(largest),
            ];
            let short: BTreeMap<Amount, [u64; 2]> = (0..4)
                .filter(|i| needs[*i] > left[*i])
                .map(|i| (AMOUNTS[i], [needs[i], left[i]]))
                .collect();
            if short.is_empty() {
                left = std::array::from_fn(|i| left[i] - needs[i]);
                largest = largest.max(read.charge.scratch);
            } else {
                over.insert(*node, short);
            }
        }

        let d = run(&[app(1, named, scene)]);
        for (node, verdict) in verdicts(&d) {
            let Some(short) = over.get(&node) else {
                assert_eq!(verdict, Verdict::Drawn, "{case}: {node}");
                continue;
            };
            let listed = refusal(&d, node);
            assert_eq!(verdict, Verdict::FallsBack(listed.reason), "{case}: {node}");
            let a = amount(listed.reason).expect("only amounts refuse here");
            let order = [
                Amount::Backdrops,
                Amount::Area,
                Amount::Passes,
                Amount::Bytes,
            ];
            let first = order.into_iter().find(|a| short.contains_key(a));
            assert_eq!(first, Some(a), "{case}: {node}, {short:?}");
            let figures = listed.short.map(|s| [s.needed, s.left]);
            let what = format!("{case}: {node}, {:?} of {short:?}", listed.reason);
            assert_eq!(figures, short.get(&a).copied(), "{what}");
            assert!(figures.is_some(), "{what}");
            if a == Amount::Bytes {
                let is_named = listed.reason != Reason::Memory;
                assert_eq!(is_named, named.bytes.is_some(), "{what}");
            }
            refused += 1;
        }
        assert_eq!(d.refusals.len(), over.len(), "{case}");
    }
    assert!(refused > 5_000, "only {refused} are refused");
}

/// Section 5: a panel grows through a limit on the area and shrinks again,
/// with a smaller one behind it.
///
/// By hand, sigma 8: texels of 2 pixels, a reach of 12 of them. A side of w
/// is w / 2 texels, one more on each side for the output and 12 more for the
/// input: w + 52 pixels. The one behind, 200 wide, has 252² = 63,504.
/// Of 500,000:
///
/// - up to w = 608 both fit: 660² + 63,504 = 499,104;
/// - from 616 the front one alone: 668² + 63,504 = 509,728;
/// - up to 648, 700² = 490,000; from 656, 708² = 501,264, the one behind
///   alone, back again.
///
/// Asked ahead, the last frame's scene gives the last frame's list.
///
/// Mutations: anything of an earlier frame that is read; the front one kept
/// because it was drawn before; the grown region without its reach.
#[test]
fn a_panel_grows_through_a_limit_and_back() {
    let limits = Limits {
        area: Some(500_000),
        ..Limits::DEFAULT
    };
    let square = |node, side| glass(node, panel([side; 2], [3840, 2160], 8.0));
    let at = |side: i32| {
        let scene = [square(1, 200), square(2, side)];
        decide(ROOT, &scene, [3840, 2160], NORMAL, &limits)
    };
    let last = at(800);
    let area = Reason::Limit(Amount::Area);
    let there: Vec<i32> = (12..=100).map(|n| 8 * n).collect();
    let mut before = u64::MAX;
    for side in there.iter().chain(there.iter().rev()).copied() {
        let d = at(side);
        let grown = (side + 52) as u64 * (side + 52) as u64;
        let (want, listed): (&[u64], _) = match side {
            ..=608 => (&[1, 2], None),
            609..=648 => (&[2], Some((1, 63_504, 500_000 - grown))),
            _ => (&[1], Some((2, grown, 500_000))),
        };
        assert_eq!(drawn(&d), want, "{side}");
        assert_eq!(d.refusals.len(), usize::from(listed.is_some()), "{side}");
        if let Some((node, needed, left)) = listed {
            assert_eq!(refusal(&d, node).reason, area, "{side}");
            assert_eq!(refusal(&d, node).short, short(needed, left), "{side}");
        }
        // What is left shrinks before anything falls back.
        let left = used(&d, 0).left.area.expect("a limit is set");
        if side <= 608 {
            assert_eq!(left, 500_000 - grown - 63_504, "{side}");
        }
        if side == 800 {
            assert_eq!(d, last);
        }
        before = before.min(left);
    }
    assert_eq!(before, 896);
}

/// Charges and sums as large as can be do not wrap: what does not fit is
/// listed with them, and where nothing is limited they are drawn.
///
/// Mutation: any sum in wrapping integers, or in checked ones.
#[test]
fn figures_past_all_numbers_stay_the_largest() {
    let most = u64::MAX;
    let mut inside = blurs(1, 2, charge(most, most, most, most));
    inside.extend(blurs(3, 3, charge(most, most, 10, 10)));
    let scene = [app(1, NONE, inside)];
    let d = run(&scene);
    assert_eq!(drawn(&d), [3, 4, 5]);
    assert_eq!(refusal(&d, 1).reason, Reason::Memory);
    assert_eq!(refusal(&d, 1).short, short(most, 5960));
    let own = used(&d, 1).own;
    assert_eq!((own.area, own.passes, own.bytes), (most, most, 40));

    let told = tell(ROOT, &scene, &d, &[]);
    let [viewport] = &report(&told, 0).viewports[..] else {
        panic!("the root has one viewport");
    };
    let charged = Spent {
        area: most,
        passes: most,
        backdrops: 0,
        bytes: most,
    };
    assert_eq!(viewport.charged, charged);
}

/// The sums of images that an embedder is told do not wrap either, with no
/// scratch beside them that would fill them up again: not within a session,
/// nor from one session to the one that embeds it.
///
/// Mutation: the bytes of two sums added in wrapping integers, which gives
/// one less than the largest number.
#[test]
fn images_past_all_numbers_stay_the_largest() {
    let most = u64::MAX;
    let one = charge(0, 1, most, 0);
    let nested = vec![blur(1, one, Vec::new()), app(2, NONE, blurs(2, 1, one))];
    for inside in [blurs(1, 2, one), nested] {
        let scene = [app(1, NONE, inside)];
        let told = tell(ROOT, &scene, &run(&scene), &[]);
        let bytes: Vec<u64> = (report(&told, 0).viewports.iter())
            .map(|v| v.charged.bytes)
            .collect();
        assert_eq!(bytes, [most]);
    }
}

/// Who is told what, by example: the scene of
/// `a_session_under_a_limited_one_is_limited`.
///
/// By hand: in the session inside, eight of an area of 50, one pass and 100
/// bytes, with one scratch of 50, are 400, 8 and 850; two are refused. With
/// the client's own 300, 4 and 200 + 100, the root sees 700, 12 and 1150.
///
/// Mutations: the sums over what is drawn; a session inside left out of
/// what the root is told, or shown to it apart; the scratch summed.
#[test]
fn what_each_session_is_told() {
    let client = CostLimits {
        area: Some(1000),
        passes: Some(10),
        backdrops: 1,
        bytes: Some(2000),
    };
    let own = charge(300, 4, 200, 100);
    let mut inside = blurs(1, 1, own);
    inside.push(app(2, NONE, blurs(11, 8, charge(50, 1, 100, 50))));
    let scene = [app(1, client, inside), app(3, NONE, Vec::new())];
    let d = run(&scene);
    let told = tell(ROOT, &scene, &d, &[]);
    assert_eq!(told.len(), 4);

    let viewport =
        |session, [area, passes, bytes]: [u64; 3], refused: &[(Reason, u32)]| ViewportCost {
            session: SessionId(session),
            charged: Spent {
                area,
                passes,
                backdrops: 0,
                bytes,
            },
            refused: refused.iter().copied().collect(),
        };
    let root = report(&told, 0);
    assert!(root.charges.is_empty() && root.refusals.is_empty());
    let below = viewport(1, [700, 12, 1150], &[(PASSES, 2)]);
    assert_eq!(root.viewports, [below, viewport(3, [0, 0, 0], &[])]);

    let cost = NodeCost {
        node: NodeId(1),
        session: SessionId(1),
        charge: own,
    };
    let client = report(&told, 1);
    assert_eq!(client.charges, [cost]);
    assert!(client.refusals.is_empty());
    assert_eq!(client.left, used(&d, 1).left);
    let below = viewport(2, [400, 8, 850], &[(PASSES, 2)]);
    assert_eq!(client.viewports, [below]);

    let inner = report(&told, 2);
    assert_eq!(inner.charges.len(), 8);
    let mut refused: Vec<u64> = inner.refusals.iter().map(|r| r.node.0).collect();
    refused.sort_unstable();
    assert_eq!(refused, [11, 12]);
    assert!(inner.viewports.is_empty());
}

/// Over random scenes: every node's charge is told to its session, once and
/// as given, and to no other; so are the refusals; and an embedder has of
/// each viewport of its own the sums of all below it and the counts by
/// reason.
///
/// Mutations: as above; a report by node order in place of session; a
/// grandchild's viewport listed at the root.
#[test]
fn each_is_told_of_its_own() {
    let mut rng = Rng::new(0xc1_06);
    for case in 0..1_500 {
        let making = Making {
            most: charge(500, 6, 500, 800),
            granted: 1,
            names: rng.one_in(2),
            odd: rng.one_in(2),
        };
        let size = rng.int(1, 60);
        let scene = random_scene(&mut rng, size, &making);
        let d = run(&scene);
        let r = Reading::of(&scene);
        let told = tell(ROOT, &scene, &d, &[]);
        assert_eq!(told.len(), r.children.len(), "{case}");
        for (session, children) in &r.children {
            let what = format!("{case}: session {session}");
            let of = report(&told, *session);
            let mut charges: Vec<(u64, u64, Charge)> = of
                .charges
                .iter()
                .map(|c| (c.node.0, c.session.0, c.charge))
                .collect();
            charges.sort_unstable_by_key(|c| c.0);
            let own = r.nodes.iter().filter(|(_, read)| read.session == *session);
            let own: Vec<_> = own.map(|(n, read)| (*n, *session, read.charge)).collect();
            assert_eq!(charges, own, "{what}");

            let mut refusals = of.refusals.clone();
            refusals.sort_unstable_by_key(|r| r.node);
            let mut listed = d.refusals.clone();
            listed.retain(|r| r.session.0 == *session);
            listed.sort_unstable_by_key(|r| r.node);
            assert_eq!(refusals, listed, "{what}");
            assert_eq!(of.left, used(&d, *session).left, "{what}");

            let viewports = children.iter().map(|child| {
                let below = r.within(*child);
                let mut refused = BTreeMap::new();
                for l in &d.refusals {
                    if below.contains(&l.session.0) {
                        *refused.entry(l.reason).or_insert(0) += 1;
                    }
                }
                ViewportCost {
                    session: SessionId(*child),
                    charged: r.sum(|_, read| below.contains(&read.session)),
                    refused,
                }
            });
            assert_eq!(of.viewports, viewports.collect::<Vec<_>>(), "{what}");
        }
        // The charges of the decisions are the same ones.
        assert_eq!(d.charges.len(), r.nodes.len(), "{case}");
        for cost in &d.charges {
            let read = &r.nodes[&cost.node.0];
            assert_eq!((cost.session.0, cost.charge), (read.session, read.charge));
        }
    }
}

/// Work and measured time go to the root and to nobody else, whole; and
/// however they differ, what the others are told does not.
///
/// Mutations: a session given its own work; the frames kept from the root;
/// the times of an effect told to its session.
#[test]
fn work_and_time_go_to_the_root_only() {
    let one = charge(100, 4, 100, 50);
    let glazed = CostLimits {
        backdrops: 1,
        ..NONE
    };
    let inside = vec![glass(2, one), app(2, NONE, blurs(3, 1, one))];
    let scene = [
        blur(1, one, Vec::new()),
        app(1, glazed, inside),
        shadow(4, charge(0, 0, 10, 0)),
    ];
    let d = run(&scene);
    assert_eq!(drawn(&d), [1, 2, 3, 4]);

    // A panel made anew because what is beneath it changed, or kept.
    let frame = |frame, made: u64, times| FrameCost {
        frame,
        work: [(1, 0), (2, 1), (3, 2), (4, 0)]
            .map(|(node, session)| NodeWork {
                node: NodeId(node),
                session: SessionId(session),
                area: made * 100,
                passes: made * 4,
                bytes: made * 100,
            })
            .into(),
        times,
    };
    let (node, session) = (NodeId(2), SessionId(1));
    let seconds = |of, seconds| PassSeconds { of, seconds };
    let known = Times::Known(vec![
        seconds(Timed::SecondRender { node, session }, 1.5e-3),
        seconds(Timed::Blur { node, session }, 4e-5),
        seconds(Timed::Shadows, 2e-5),
    ]);
    let made = [frame(7, 1, known), frame(8, 1, Times::Pending)];
    let kept = [frame(7, 0, Times::Unavailable)];

    let quiet = tell(ROOT, &scene, &d, &[]);
    for frames in [&made[..], &kept[..], &[]] {
        let told = tell(ROOT, &scene, &d, frames);
        let root = report(&told, 0);
        assert_eq!(root.frames, frames);
        let plain = SessionReport {
            frames: Vec::new(),
            ..root.clone()
        };
        assert_eq!(&plain, report(&quiet, 0));
        for session in [1, 2] {
            let of = report(&told, session);
            assert!(of.frames.is_empty());
            assert_eq!(of, report(&quiet, session));
        }
    }
}

/// With limits named for it that fit within its embedder's, and the
/// embedder's side held fixed, a session's whole report is the same whatever
/// a sibling holds: also when the sibling is beneath its frosted panel, in
/// front of it, or has no name.
///
/// By hand: the root spends 200, 5 and 100 + 50 of its own; the names are 1500,
/// 30 and 2000 for each of two, which leaves room in 4000, 80 and 6000.
///
/// Mutations: a named child served after those without a name; what is left
/// told as what the embedder has left; a named limit cut to an equal part; a
/// count over the display in a session's report.
#[test]
fn a_sibling_changes_nothing_that_is_told() {
    let mut rng = Rng::new(0xc1_07);
    let limits = Limits {
        area: Some(4000),
        passes: Some(80),
        ..Limits::DEFAULT
    };
    let name = CostLimits {
        area: Some(1500),
        passes: Some(30),
        backdrops: 3,
        bytes: Some(2000),
    };
    let making = Making {
        most: charge(500, 6, 400, 500),
        granted: 1,
        names: true,
        odd: true,
    };
    let mut refused = 0;
    for case in 0..800 {
        let size = rng.int(1, 14);
        let mut own = numbered(random_scene(&mut rng, size, &making), 1);
        own.push(glass(1_000_000, charge(300, 4, 200, 300)));
        let mut first: Option<SessionReport> = None;
        for turn in 0..5 {
            let size = rng.int(1, 25);
            let beneath = numbered(random_scene(&mut rng, size, &making), 2);
            let front = numbered(random_scene(&mut rng, size, &making), 3);
            let root = blur(2_000_000, charge(200, 5, 100, 50), Vec::new());
            let session = app(1, name, own.clone());
            // Never more than two names, so that they fit.
            let scene = match turn {
                0 | 3 => vec![root, app(2, name, beneath), session, app(3, NONE, front)],
                1 => vec![root, session, app(3, NONE, front)],
                2 => vec![root, session, app(3, name, front)],
                _ => vec![root, app(2, name, beneath), session],
            };
            let d = decide(ROOT, &scene, DISPLAY, NORMAL, &limits);
            let told = tell(ROOT, &scene, &d, &[]);
            let of = report(&told, 1);
            let first = first.get_or_insert_with(|| of.clone());
            assert_eq!(of, first, "{case}, {turn}");
            refused += of.refusals.len();
        }
    }
    assert!(refused > 500, "only {refused} are refused");
}

/// A random scene with its nodes and sessions numbered apart from those of
/// others: each has `space` in front.
fn numbered(mut entries: Vec<Entry>, space: u64) -> Vec<Entry> {
    let number = |id: u64| space * 10_000 + id;
    for entry in &mut entries {
        match entry {
            Entry::Effect(e) => {
                e.node = NodeId(number(e.node.0));
                e.inside = numbered(std::mem::take(&mut e.inside), space);
            }
            Entry::Shadow(s) => s.node = NodeId(number(s.node.0)),
            Entry::Viewport(v) => {
                v.session = SessionId(number(v.session.0));
                v.inside = numbered(std::mem::take(&mut v.inside), space);
            }
        }
    }
    entries
}
