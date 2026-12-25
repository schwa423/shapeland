// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one limit that is built in, on bytes, with the scratch charged once a
//! session: design/035, section 4. The sums are done by hand.

mod common;
mod costs;

use common::Rng;
use costs::{
    DISPLAY, Making, NONE, NORMAL, ROOT, Reading, app, blur, blurs, charge, drawn, glass, panel,
    random_scene, refusal, run, shadow, short, used,
};
use shapeland_effects::{Amount, Charge, CostLimits, Entry, Limits, Reason, decide};

/// The four parts of the charge of the design's table, at 3840 × 2160.
///
/// By hand, for m = 0, 1, 3 and 4. The output is the display in texels of
/// 2^m pixels, and one more on every side. The input is the output with
/// ⌈3 sigma / 2^m⌉ texels more on every side, 12, 12, 8 and 8, in pixels:
///
/// | Sigma | Output, texels | Input, texels | Input, pixels |
/// |---|---|---|---|
/// | 4 | 3842 × 2162 | 3866 × 2186 | 3866 × 2186 |
/// | 8 | 1922 × 1082 | 1946 × 1106 | 3892 × 2212 |
/// | 20 | 482 × 272 | 498 × 288 | 3984 × 2304 |
/// | 40 | 242 × 137 | 258 × 153 | 4128 × 2448 |
///
/// The images are both, at four bytes. The scratch is the output's columns
/// by the input's rows of texels, and the halvings of the input, at eight.
///
/// Mutations: images and scratch exchanged; the output's area for the
/// input's; m + 2 passes; the halvings counted with the images.
#[test]
fn a_full_screen_panels_charge() {
    let all = [3840, 2160];
    let of = |sigma| panel(all, all, sigma);
    // 4 (8,451,076 + 8,306,404) and 8 · 8,398,612.
    assert_eq!(of(4.0), charge(8_451_076, 3, 67_029_920, 67_188_896));
    // 4 (8,609,104 + 2,079,604) and 8 (2,125,732 + 2,152,276).
    assert_eq!(of(8.0), charge(8_609_104, 4, 42_754_832, 34_224_064));
    // 4 (9,179,136 + 131,104) and 8 (138,816 + 2,294,784 + 573,696 + 143,424).
    assert_eq!(of(20.0), charge(9_179_136, 6, 37_240_960, 25_205_760));
    // 4 (10,105,344 + 33,154) and
    // 8 (37,026 + 2,526,336 + 631,584 + 157,896 + 39,474).
    assert_eq!(of(40.0), charge(10_105_344, 7, 40_553_992, 27_138_528));
}

/// How many full-screen frosted panels fit in 6 display areas, which are
/// 6 · 4 · 3840 · 2160 = 199,065,600 bytes: the design's table.
///
/// By hand, n panels of images i and one scratch s, and what is left:
///
/// | Sigma | n | n · i + s | Left | Each with its own scratch |
/// |---|---|---|---|---|
/// | 4 | 1 | 134,218,816 | 64,846,784 | 1 |
/// | 8 | 3 | 162,488,560 | 36,577,040 | 2 |
/// | 20 | 4 | 174,169,600 | 24,896,000 | 3 |
/// | 40 | 4 | 189,354,496 | 9,711,104 | 2 |
///
/// Mutations: the scratch charged to every panel, or to none, or its least
/// in place of its largest; a panel over it not listed, or listed with the
/// scratch it does not add; the hind-most kept; 6 as 5 or 7.
#[test]
fn full_screen_panels_that_fit() {
    for (sigma, fit, images, left) in [
        (4.0, 1u64, 67_029_920, 64_846_784),
        (8.0, 3, 42_754_832, 36_577_040),
        (20.0, 4, 37_240_960, 24_896_000),
        (40.0, 4, 40_553_992, 9_711_104),
    ] {
        let one = panel([3840, 2160], [3840, 2160], sigma);
        for count in 1..=6u64 {
            let scene: Vec<Entry> = (1..=count).map(|n| glass(n, one)).collect();
            let d = decide(ROOT, &scene, [3840, 2160], NORMAL, &Limits::DEFAULT);
            let over = count.saturating_sub(fit);
            let what = format!("sigma {sigma}, {count} panels");
            assert_eq!(drawn(&d), (over + 1..=count).collect::<Vec<_>>(), "{what}");
            assert_eq!(d.refusals.len() as u64, over, "{what}");
            for node in 1..=over {
                let refusal = refusal(&d, node);
                assert_eq!(refusal.reason, Reason::Memory, "{what}");
                assert_eq!(refusal.short, short(images, left), "{what}");
            }
            if over > 0 {
                assert_eq!(used(&d, 0).left.bytes, left, "{what}");
            }
        }
    }
}

/// The number is the caller's to change. With 8 display areas, 265,420,800
/// bytes, a second panel at sigma 4 is drawn, 2 · 67,029,920 + 67,188,896 =
/// 201,248,736, and a third is not. On 1920 × 1080 the parts are larger
/// beside the display: one panel at sigma 4, three at 8, four at 20, three
/// at 40.
///
/// Mutation: 6 written as a number in place of the limit.
#[test]
fn other_displays_and_another_number() {
    let count = |display: [i32; 2], sigma, limits: &Limits| {
        let one = panel(display, display, sigma);
        let scene: Vec<Entry> = (1..=8).map(|n| glass(n, one)).collect();
        let size = display.map(|side| side as u32);
        drawn(&decide(ROOT, &scene, size, NORMAL, limits)).len()
    };
    let eight = Limits {
        display_areas: 8,
        ..Limits::DEFAULT
    };
    assert_eq!(count([3840, 2160], 4.0, &eight), 2);
    let small = [4.0, 8.0, 20.0, 40.0].map(|s| count([1920, 1080], s, &Limits::DEFAULT));
    assert_eq!(small, [1, 3, 4, 3]);
}

/// One effect with a large scratch, behind three with a small one, in a
/// session that has the display's 6000 bytes.
///
/// By hand: the three have images of 500 and scratch of 300. The front one
/// is charged 800; the scratch is there for the next two, 500 each: 1800,
/// and 4200 are left. The large one has images of 1000. With scratch of
/// 3500 it adds 3500 - 300 = 3200, together 4200: it fits to the byte. With
/// 3501 it needs 4201.
///
/// Mutations: the scratch charged whole when a larger one comes; the sum of
/// the scratches; `<` for `<=`.
#[test]
fn a_larger_scratch_adds_what_it_is_larger_by() {
    let scene = |scratch| {
        let mut scene = blurs(1, 1, charge(0, 1, 1000, scratch));
        scene.extend(blurs(2, 3, charge(0, 1, 500, 300)));
        scene
    };
    let d = run(&scene(3500));
    assert_eq!(drawn(&d), [1, 2, 3, 4]);
    assert_eq!(used(&d, 0).own.bytes, 6000);
    assert_eq!(used(&d, 0).left.bytes, 0);

    let d = run(&scene(3501));
    assert_eq!(drawn(&d), [2, 3, 4]);
    assert_eq!(refusal(&d, 1).reason, Reason::Memory);
    assert_eq!(refusal(&d, 1).short, short(4201, 4200));
    assert_eq!(used(&d, 0).own.bytes, 1800);
}

/// The same effect in front, where it is served first, and not drawn: its
/// scratch does not serve those behind it, for it is not there.
///
/// By hand: 1000 + 5500 are more than 6000; then 800, 500 and 500.
///
/// Mutation: the largest scratch taken over effects that are not drawn.
#[test]
fn the_scratch_of_a_refused_effect_is_not_there() {
    let mut scene = blurs(1, 3, charge(0, 1, 500, 300));
    scene.extend(blurs(4, 1, charge(0, 1, 1000, 5500)));
    let d = run(&scene);
    assert_eq!(drawn(&d), [1, 2, 3]);
    assert_eq!(refusal(&d, 4).short, short(6500, 6000));
    assert_eq!(used(&d, 0).own.bytes, 1800);
}

/// A shadow has no scratch and does not end the scratch of the effects
/// around it: 200 + 400, then 100, then 200.
///
/// Mutation: the scratch charged again after a shadow.
#[test]
fn a_shadow_between_two_effects() {
    let one = charge(0, 1, 200, 400);
    let scene = [
        blur(1, one, Vec::new()),
        shadow(2, charge(0, 0, 100, 0)),
        blur(3, one, Vec::new()),
    ];
    assert_eq!(used(&run(&scene), 0).own.bytes, 900);
}

/// The scratch counts once in what a session needs, so that what it does not
/// need goes to a sibling.
///
/// By hand: each has 3000 of the 6000. The first needs 2 · 500 + 1000 =
/// 2000, and the 1000 over go to the second, whose four of 1000 then fit.
/// Counted twice, the first would need 3000 and the second hold three.
///
/// Mutations: a need that sums the scratches; one scratch for all sessions,
/// the second then holding more than there is.
#[test]
fn a_sessions_need_has_one_scratch() {
    let scene = [
        app(1, NONE, blurs(1, 2, charge(0, 1, 500, 1000))),
        app(2, NONE, blurs(11, 4, charge(0, 1, 1000, 0))),
    ];
    let d = run(&scene);
    assert_eq!(drawn(&d), [1, 2, 11, 12, 13, 14]);
    assert_eq!(used(&d, 1).held.bytes, 2000);
    assert_eq!(used(&d, 2).held.bytes, 4000);
}

/// Each session is charged a scratch of its own, also for an effect as large
/// as its sibling's: one session's need says nothing of the other's.
///
/// By hand: 1000 + 1500 a session, together 5000, and not 3500.
///
/// Mutation: one scratch charged for the display.
#[test]
fn two_sessions_have_two_scratches() {
    let one = charge(0, 1, 1000, 1500);
    let scene = [
        app(1, NONE, blurs(1, 1, one)),
        app(2, NONE, blurs(2, 1, one)),
    ];
    let d = run(&scene);
    assert_eq!(drawn(&d), [1, 2]);
    let own = [1, 2].map(|session| used(&d, session).own.bytes);
    assert_eq!(own, [2500, 2500]);
    let mut third = scene.to_vec();
    third.push(app(3, NONE, blurs(3, 1, one)));
    // 2000 each: none of the three fits, though 3 · 1000 + 1500 would.
    assert!(drawn(&run(&third)).is_empty());
}

/// The scratch counts once within a named limit, and what does not fit in
/// the name is listed under it and not as the display's memory.
///
/// By hand: 2 · 500 + 1000 = 2000 fits a name of 2000; under 1999 the front
/// one takes 1500, and 499 are left where 500 are needed.
///
/// Mutations: the scratch charged twice within a name; `Memory` for a name.
#[test]
fn a_named_limit_has_one_scratch() {
    let under = |bytes| {
        let limits = CostLimits {
            bytes: Some(bytes),
            ..NONE
        };
        run(&[app(1, limits, blurs(1, 2, charge(0, 1, 500, 1000)))])
    };
    assert_eq!(drawn(&under(2000)), [1, 2]);
    let d = under(1999);
    assert_eq!(drawn(&d), [2]);
    assert_eq!(refusal(&d, 1).reason, Reason::Limit(Amount::Bytes));
    assert_eq!(refusal(&d, 1).short, short(500, 499));
}

/// A name past what the embedder has left is not what stops a session: the
/// display's memory is, and the refusal says so.
///
/// By hand: the root spends 4500 of 6000. Under a name of 2000 the session
/// has the 1500 that are left: the front one takes 1000, and 500 are left
/// where 1000 are needed. Under a name of 1500, which is all of what is
/// left, it is the same, and there it is the name.
///
/// Mutation: `Limit` wherever bytes are named.
#[test]
fn a_name_past_what_is_left_is_not_the_reason() {
    for (name, reason) in [(2000, Reason::Memory), (1500, Reason::Limit(Amount::Bytes))] {
        let limits = CostLimits {
            bytes: Some(name),
            ..NONE
        };
        let mut scene = blurs(1, 1, charge(0, 1, 4500, 0));
        scene.push(app(1, limits, blurs(2, 2, charge(0, 1, 1000, 0))));
        let d = run(&scene);
        assert_eq!(drawn(&d), [1, 3], "a name of {name}");
        assert_eq!(refusal(&d, 2).reason, reason, "a name of {name}");
        assert_eq!(refusal(&d, 2).short, short(1000, 500), "a name of {name}");
    }
}

/// A session's large effect costs only itself. Whatever else is in the
/// scene, its own small effects and its sibling's are drawn.
///
/// By hand: the first session's need is past every share, so each of the two
/// has 3000 unless it needs less. The second needs 2 · 400 + 200 = 1000, so
/// the first has 5000: the small ones take 300 + 100 + 100, and the large
/// one needs 100 + 4900 where 4500 are left.
///
/// Mutation: a session whose need is past its share draws nothing.
#[test]
fn a_large_effect_costs_only_itself() {
    let mut first = blurs(1, 1, charge(0, 1, 100, 5100));
    first.extend(blurs(2, 3, charge(0, 1, 100, 200)));
    let second = blurs(11, 2, charge(0, 1, 400, 200));
    let d = run(&[app(1, NONE, first), app(2, NONE, second)]);
    assert_eq!(drawn(&d), [2, 3, 4, 11, 12]);
    assert_eq!(refusal(&d, 1).reason, Reason::Memory);
    assert_eq!(refusal(&d, 1).short, short(5000, 4500));
}

/// Over random scenes: what a session is said to spend is its drawn nodes'
/// images and their largest scratch; and what all are charged is never under
/// what is held, the images and one scratch for the display, nor over the
/// display's bytes.
///
/// Mutations: those above.
#[test]
fn what_is_charged_covers_what_is_held() {
    let mut rng = Rng::new(0xc1_01);
    let mut full = 0;
    for case in 0..2_000 {
        let making = Making {
            most: charge(0, 1, 700, rng.pick(&[0, 900, 3000])),
            granted: 100,
            names: rng.one_in(2),
            odd: rng.one_in(2),
        };
        let size = rng.int(1, 50);
        let scene = random_scene(&mut rng, size, &making);
        let d = decide(ROOT, &scene, DISPLAY, NORMAL, &Limits::DEFAULT);
        let r = Reading::of(&scene);
        let drawn = drawn(&d);
        let is_drawn = |node: u64| drawn.binary_search(&node).is_ok();
        for session in r.children.keys() {
            let own = r.sum(|n, read| is_drawn(n) && read.session == *session);
            assert_eq!(used(&d, *session).own, own, "{case}: session {session}");
        }
        let charges: Vec<Charge> = drawn.iter().map(|n| r.nodes[n].charge).collect();
        let images: u64 = charges.iter().map(|c| c.images).sum();
        let scratch = charges.iter().map(|c| c.scratch).max().unwrap_or(0);
        let charged: u64 = d.sessions.iter().map(|u| u.own.bytes).sum();
        assert!(images + scratch <= charged, "{case}: too little is charged");
        assert!(charged <= 6000, "{case}: {charged}");
        full += u32::from(d.refusals.iter().any(|r| r.reason == Reason::Memory));
    }
    assert!(full > 300, "only {full} scenes are cut by memory");
}
