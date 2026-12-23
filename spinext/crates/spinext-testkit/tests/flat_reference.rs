// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the R19b reference (`flat_reference`) itself: example 9.10
//! figure by figure, the prepared fill's segment order, the by-hand cases of design/016's
//! testing plan, agreement with `spinext-metal/tests/gpu_xform.rs`'s
//! reference, the two inferences on generated near-limit fills, and
//! F6's clamp on cases worked by hand.

use std::time::Instant;

use spinext_core::{FillRule, Path, PathCommand, Point, Segment};
use spinext_testkit::flat::{
    ExpectedPlace, FlatCase, FlatInput, by_hand_inputs, clamp_cases, clamp_inputs, down,
    expected_case, fixture_file_text, fixture_inputs, fixture_path, fixture_text, flatten_cases,
    k_decides_n, level_for, random_path, reference_fixture_text, up,
};
use spinext_testkit::flat_reference::{
    FlatError, PlaceError, RefFlat, Refusal, budget_ratio, checks, flatten_ref, frobenius, p2,
    place_ref, rnd, row_sum, segments_ref, vertex_ref, vertices_ref,
};
use spinext_testkit::rng::Rng;

/// Example 9.10's path: the square [0, 2] × [0, 1].
fn square_9_10() -> Path {
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .line_to(2.0, 0.0)
        .line_to(2.0, 1.0)
        .line_to(0.0, 1.0)
        .close();
    p
}

const ID: [f64; 4] = [1.0, 0.0, 0.0, 1.0];

/// Example 9.10, every figure against the text, bit for bit, the
/// segments in order.
#[test]
fn example_9_10() {
    let flat = flatten_ref(&square_9_10(), FillRule::NonZero, 2.0).expect("9.10 flattens");
    let fig = flat.figures.expect("a box");
    println!("9.10 box {:?}", fig.bbox);
    assert_eq!(
        fig.bbox.map(f64::to_bits),
        [0.0, 2.0, 0.0, 1.0].map(f64::to_bits)
    );
    println!("9.10 o {:?} h {} e {}", fig.origin, fig.h, fig.e);
    assert_eq!(fig.origin.map(f64::to_bits), [1.0, 0.5].map(f64::to_bits));
    assert_eq!(fig.h.to_bits(), 1.0f64.to_bits());
    assert_eq!(fig.e, -28);
    let (a, b) = (1i32 << 28, 1i32 << 27);
    println!("9.10 stored points {:?}", flat.points);
    assert_eq!(flat.points, vec![[-a, -b], [a, -b], [a, b], [-a, b]]);
    println!("9.10 Q {:?}", flat.q_max);
    assert_eq!(flat.q_max, [1 << 28, 1 << 27]);
    println!("9.10 stored segments {}", flat.segment_count());
    assert_eq!(flat.segment_count(), 4);
    assert_eq!(flat.subpath_ends, vec![4]);

    let frob = spinext_testkit::flat_reference::frobenius(ID);
    println!("9.10 ‖M‖_F {frob:?}");
    assert_eq!(frob.to_bits(), core::f64::consts::SQRT_2.to_bits());
    assert!(frob <= 2.0);

    // t = (0.25, 0).
    let placed = place_ref(&flat, ID, [0.25, 0.0])
        .expect("accepted")
        .expect("integers");
    println!("9.10 t (0.25, 0): A {:?} C {:?}", placed.a, placed.c);
    assert_eq!(placed.a, [1 << 16, 0, 0, 1 << 16]);
    assert_eq!(placed.c, [5 << 42, 1 << 43]);
    let v = vertices_ref(&flat, &placed);
    let segs = segments_ref(&flat, &v);
    println!("9.10 t (0.25, 0): segments {segs:?}");
    assert_eq!(
        segs,
        vec![
            Segment::new(8, 0, 72, 0),
            Segment::new(72, 0, 72, 32),
            Segment::new(72, 32, 8, 32),
            Segment::new(8, 32, 8, 0),
        ]
    );
    budget_ratio(&flat, ID, [0.25, 0.0], &placed);

    // t = (1/64, 0).
    let t = [1.0 / 64.0, 0.0];
    let placed = place_ref(&flat, ID, t)
        .expect("accepted")
        .expect("integers");
    println!("9.10 t (1/64, 0): A {:?} C {:?}", placed.a, placed.c);
    assert_eq!(placed.a, [1 << 16, 0, 0, 1 << 16]);
    assert_eq!(placed.c, [(1 << 44) + (1 << 38), 1 << 43]);
    let (x, s) = spinext_testkit::flat_reference::vertex_ref(&placed, flat.points[0]);
    println!("9.10 t (1/64, 0): first vertex S {s:?} X {x:?}");
    assert_eq!(s[0], 1 << 38);
    assert_eq!(x[0], 1);
    let v = vertices_ref(&flat, &placed);
    let segs = segments_ref(&flat, &v);
    println!("9.10 t (1/64, 0): segments {segs:?}");
    assert_eq!(
        segs,
        vec![
            Segment::new(1, 0, 65, 0),
            Segment::new(65, 0, 65, 32),
            Segment::new(65, 32, 1, 32),
            Segment::new(1, 32, 1, 0),
        ]
    );
    budget_ratio(&flat, ID, t, &placed);
    // "as R19 gives for the path moved by 1/64": spinext-core's prepare.
    let mut moved = Path::new();
    moved
        .move_to(t[0], 0.0)
        .line_to(2.0 + t[0], 0.0)
        .line_to(2.0 + t[0], 1.0)
        .line_to(t[0], 1.0)
        .close();
    let r19 = spinext_core::prepare(&spinext_core::Fill {
        path: moved,
        rule: FillRule::NonZero,
        transform: spinext_core::Transform::IDENTITY,
    })
    .expect("R19 prepares it");
    assert_eq!(r19.segments, segs);
}

/// R19b's segment order on two drawn subpaths and a curve: subpaths in
/// path order; within each, v_0 → v_1, ..., v_{k−2} → v_{k−1}, then
/// v_{k−1} → v_0.
#[test]
fn segments_in_order() {
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .line_to(4.0, 0.0)
        .quad_to(Point::new(4.0, 4.0), Point::new(0.0, 4.0))
        .close()
        .move_to(8.0, 8.0)
        .line_to(6.0, 8.0)
        .line_to(6.0, 6.0);
    let r = flatten_ref(&p, FillRule::EvenOdd, 4.0).expect("flattens");
    let k0 = r.subpath_ends[0] as usize;
    assert!(
        k0 > 3,
        "the curve gives interior points: {:?}",
        r.subpath_ends
    );
    assert_eq!(r.subpath_ends, vec![k0 as u32, k0 as u32 + 3]);
    let placed = place_ref(&r, ID, [0.0, 0.0])
        .expect("accepted")
        .expect("integers");
    let v = vertices_ref(&r, &placed);
    let segs = segments_ref(&r, &v);
    let mut want = Vec::new();
    for (start, end) in [(0, k0), (k0, k0 + 3)] {
        for i in start..end - 1 {
            want.push(Segment::new(v[i][0], v[i][1], v[i + 1][0], v[i + 1][1]));
        }
        want.push(Segment::new(
            v[end - 1][0],
            v[end - 1][1],
            v[start][0],
            v[start][1],
        ));
    }
    assert_eq!(segs, want);
    assert_eq!(segs[0], Segment::new(0, 0, 128, 0));
    assert_eq!(segs[k0 - 1], Segment::new(0, 128, 0, 0));
    assert_eq!(
        segs[k0..],
        [
            Segment::new(256, 256, 192, 256),
            Segment::new(192, 256, 192, 192),
            Segment::new(192, 192, 256, 256),
        ]
    );
}

/// The constants' bits are the f64 nearest 64/15, 64/5 and √2·2^−29.
#[test]
fn constants_are_the_nearest_f64() {
    use spinext_testkit::flat_reference::{K2, K3, R};
    // |K·d − n| against the neighbours', exactly in i128 (K = mant·2^−50
    // for K2 in [4, 8) and 2^−49 for K3 in [8, 16)).
    let dist = |k: f64, d: i128, n: i128, shift: u32| {
        let mant = i128::from(k.to_bits() & ((1u64 << 52) - 1) | (1u64 << 52));
        (mant * d - (n << shift)).abs()
    };
    for (k, d, n, shift) in [(K2, 15, 64, 50), (K3, 5, 64, 49)] {
        let here = dist(k, d, n, shift);
        assert!(here < dist(up(k), d, n, shift) && here < dist(down(k), d, n, shift));
    }
    assert_eq!(K2, 64.0 / 15.0);
    assert_eq!(K3, 64.0 / 5.0);
    assert_eq!(R.to_bits(), (core::f64::consts::SQRT_2 * p2(-29)).to_bits());
}

fn flat_of(name: &str) -> (FlatInput, Result<RefFlat, FlatError>) {
    let input = by_hand_inputs()
        .into_iter()
        .find(|i| i.name == name)
        .unwrap_or_else(|| panic!("no case {name}"));
    let r = flatten_ref(&input.path, input.rule, input.level);
    (input, r)
}

/// The outcomes of a by-hand case's placements, as refusals or "ok".
fn outcomes(name: &str) -> Vec<Result<(), PlaceError>> {
    let (input, r) = flat_of(name);
    let r = r.expect("flattens");
    input
        .placements
        .iter()
        .map(|&(m, t)| place_ref(&r, m, t).map(|_| ()))
        .collect()
}

fn refused(r: Refusal) -> Result<(), PlaceError> {
    Err(PlaceError::Refused(r))
}

/// The by-hand cases of the testing plan, against values worked by hand.
#[test]
fn by_hand_cases() {
    // The vertex rule's ties at ±0.5 subpixel (toward +∞).
    let (input, r) = flat_of("9.10");
    let r = r.unwrap();
    let first = |t: [f64; 2]| {
        let p = place_ref(&r, [1.0, 0.0, 0.0, 1.0], t).unwrap().unwrap();
        vertex_ref(&p, r.points[0]).0
    };
    assert_eq!(first([-1.0 / 64.0, 0.0]), [0, 0]);
    assert_eq!(first([0.0, 1.0 / 64.0]), [0, 1]);
    assert_eq!(first([0.0, -1.0 / 64.0]), [0, 0]);
    // rnd's ties in G5.
    let p = place_ref(&r, input.placements[6].0, input.placements[6].1)
        .unwrap()
        .unwrap();
    assert_eq!(p.c, [(1 << 44) + 1, (1 << 43) - 1]);
    let p = place_ref(&r, input.placements[7].0, input.placements[7].1)
        .unwrap()
        .unwrap();
    assert_eq!(p.a, [(1 << 16) + 1, 0, 0, -(1 << 16)]);
    // G1.
    assert_eq!(outcomes("9.10")[8], Err(PlaceError::NonFiniteTransform));
    assert_eq!(outcomes("9.10")[9], Err(PlaceError::NonFiniteTransform));

    // rnd's ties in F6.
    let r = flat_of("f6-ties").1.unwrap();
    assert_eq!(r.figures.unwrap().e, -28);
    assert_eq!(r.points[2], [3, -1]);
    assert_eq!(r.points[3], [-1, 3]);

    // h = 0.
    let r = flat_of("h-zero").1.unwrap();
    let f = r.figures.unwrap();
    assert_eq!((f.h, f.e, r.q_max), (0.0, 0, [0, 0]));
    assert_eq!(r.points, vec![[0, 0], [0, 0]]);
    assert_eq!(r.segment_count(), 2);
    let p = place_ref(&r, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0])
        .unwrap()
        .unwrap();
    assert_eq!(p.a, [1 << 44, 0, 0, 1 << 44]);
    assert_eq!(p.c, [3 << 44, 4 << 44]);
    let v = vertices_ref(&r, &p);
    assert_eq!(
        segments_ref(&r, &v),
        vec![Segment::new(96, 128, 96, 128); 2]
    );

    let r = flat_of("h-zero-huge").1.unwrap();
    let f = r.figures.unwrap();
    assert_eq!(
        (f.origin, f.h, f.e),
        ([1.5 * p2(1023), -1.5 * p2(1023)], 0.0, 0)
    );
    assert_eq!(
        outcomes("h-zero-huge"),
        vec![refused(Refusal::Range), Ok(())]
    );

    // A single-vertex subpath and a zero-length LineTo.
    let r = flat_of("single-vertex-and-zero-length").1.unwrap();
    assert_eq!(r.subpath_ends, vec![1, 5, 6]);
    assert_eq!(r.segment_count(), 4);
    let p = place_ref(&r, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0])
        .unwrap()
        .unwrap();
    let segs = segments_ref(&r, &vertices_ref(&r, &p));
    assert_eq!(
        segs,
        vec![
            Segment::new(0, 0, 128, 0),
            Segment::new(128, 0, 128, 0),
            Segment::new(128, 0, 0, 96),
            Segment::new(0, 96, 0, 0),
        ]
    );

    // The empty path.
    let r = flat_of("empty").1.unwrap();
    assert!(r.figures.is_none() && r.points.is_empty() && r.subpath_ends.is_empty());
    assert_eq!(
        outcomes("empty"),
        vec![Ok(()), Ok(()), Err(PlaceError::NonFiniteTransform)]
    );

    // F1 to F5's errors and their order.
    use spinext_core::PathGrammarError as G;
    let err = |name: &str| flat_of(name).1.err();
    assert_eq!(
        err("f1-grammar"),
        Some(FlatError::Grammar {
            command: 0,
            error: G::DrawingWithoutMoveTo
        })
    );
    assert_eq!(
        err("f1-grammar-before-coordinate"),
        Some(FlatError::Grammar {
            command: 2,
            error: G::CommandAfterClose
        })
    );
    for name in [
        "f1-level-zero",
        "f1-level-negative",
        "f1-level-nan",
        "f1-level-inf",
        "f1-level-before-coordinate",
    ] {
        assert_eq!(err(name), Some(FlatError::Level), "{name}");
    }
    assert_eq!(err("f1-level-subnormal"), None);
    assert_eq!(
        err("f1-non-finite-control-point"),
        Some(FlatError::NonFinitePoint { command: 2 })
    );
    assert_eq!(
        err("f2-r-at-2^20"),
        Some(FlatError::TooManySegments {
            count: (1 << 20) + 1
        })
    );
    assert_eq!(
        err("f2-r-above-2^20"),
        Some(FlatError::CurveCount { command: 1 })
    );
    assert_eq!(
        err("f2-curve-before-count"),
        Some(FlatError::CurveCount { command: 2 })
    );
    assert_eq!(
        err("f2-overflowing-m"),
        Some(FlatError::CurveCount { command: 1 })
    );
    assert_eq!(err("f5-h-below-2^-960"), Some(FlatError::Extent));
    assert_eq!(err("f5-h-2^960"), Some(FlatError::Extent));
    let r = flat_of("f5-h-2^-960").1.unwrap();
    assert_eq!(r.figures.unwrap().e, -988);
    assert_eq!(r.points, vec![[-(1 << 28), 0], [1 << 28, 0]]);
    assert_eq!(
        outcomes("f5-h-2^-960"),
        vec![refused(Refusal::Level), Ok(())]
    );
    let r = flat_of("f5-h-below-2^960").1.unwrap();
    assert_eq!(r.figures.unwrap().e, 931);
    assert_eq!(
        outcomes("f5-h-below-2^960"),
        vec![refused(Refusal::Range), Ok(())]
    );
    let p = place_ref(&r, [p2(-960), 0.0, 0.0, 0.0], [0.0, 0.0])
        .unwrap()
        .unwrap();
    assert_eq!(p.a, [1 << 15, 0, 0, 0]);

    // G2 to G7 one ulp either side of the bound.
    let ok = Ok(());
    assert_eq!(
        outcomes("g2-boundary"),
        vec![ok, refused(Refusal::Level), ok]
    );
    assert_eq!(
        outcomes("g3-boundary"),
        vec![
            ok,
            refused(Refusal::Range),
            ok,
            ok,
            refused(Refusal::Range),
            ok
        ]
    );
    assert_eq!(
        outcomes("g4-boundary"),
        vec![ok, refused(Refusal::Origin), ok]
    );
    assert_eq!(
        outcomes("g5-boundary"),
        vec![refused(Refusal::Matrix), ok, refused(Refusal::Matrix), ok]
    );
    assert_eq!(
        outcomes("g7-boundary"),
        vec![ok, refused(Refusal::Budget), ok]
    );
    let (input, r) = flat_of("g7-boundary");
    let r = r.unwrap();
    let c = checks(&r, input.placements[0].0, input.placements[0].1);
    assert!(c.placed.unwrap().eps <= p2(-8));
    let c = checks(&r, input.placements[1].0, input.placements[1].1);
    assert!(c.g2 && c.g3 && c.g4 && c.g5 && c.g6 == Some(true) && !c.g7);
    // G6 at its bound, on the row-sum formula (G6's boundary is not
    // reachable through G2 to G5, the first inference): 2^63 − 1 passes,
    // 2^63 fails.
    let c_max = (1i128 << 63) - (1 << 38) - (1 << 29);
    assert_eq!(row_sum(1, 0, c_max, [(1 << 29) - 1, 0]), (1i128 << 63) - 1);
    assert_eq!(row_sum(1, 0, c_max + 1, [(1 << 29) - 1, 0]), 1i128 << 63);
}

/// K's bit pattern decides n: for these curves, F2's n with K2 (K3) one
/// ulp off differs; the reference uses the literal bits.
#[test]
fn k_bits_decide_n() {
    let k2 = f64::from_bits(0x4011_1111_1111_1111);
    let k3 = f64::from_bits(0x4029_9999_9999_999A);
    for (k, other, cubic) in [
        (k2, up(k2), false),
        (k2, down(k2), false),
        (k3, up(k3), true),
        (k3, down(k3), true),
    ] {
        let m = k_decides_n(k, other, 400);
        let n = ((m * 1.0) * k).sqrt().ceil().max(1.0) as usize;
        let n_other = ((m * 1.0) * other).sqrt().ceil().max(1.0) as usize;
        assert_ne!(n, n_other);
        let mut p = Path::new();
        p.move_to(0.0, 0.0);
        if cubic {
            p.cubic_to(
                Point::new(0.0, 0.0),
                Point::new(0.0, 0.0),
                Point::new(m, 0.0),
            );
        } else {
            p.quad_to(Point::new(0.0, 0.0), Point::new(m, 0.0));
        }
        let r = flatten_ref(&p, FillRule::NonZero, 1.0).unwrap();
        println!(
            "K decides n: m {m:?} ({:016x}) n {n} (with the other constant {n_other})",
            m.to_bits()
        );
        assert_eq!(r.points.len(), n + 1, "m {m:?}");
    }
}

/// A path of exactly 2^20 stored segments is accepted; one more subpath
/// makes it an error.
#[test]
fn count_at_2_20() {
    let k2 = spinext_testkit::flat_reference::K2;
    let mut s = (((1u64 << 20) - 1) as f64).powi(2) / k2;
    while ((1.0 * s) * k2).sqrt().ceil() > ((1u64 << 20) - 1) as f64 {
        s = down(s);
    }
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .quad_to(Point::new(0.0, 0.0), Point::new(1.0, 0.0));
    let r = flatten_ref(&p, FillRule::NonZero, s).expect("2^20 segments");
    assert_eq!(r.segment_count(), 1 << 20);
    p.move_to(2.0, 2.0).line_to(3.0, 3.0);
    assert_eq!(
        flatten_ref(&p, FillRule::NonZero, s),
        Err(FlatError::TooManySegments {
            count: (1 << 20) + 2
        })
    );
}

/// The input a fixture case holds.
fn input_of(c: &FlatCase) -> FlatInput {
    FlatInput {
        name: c.name.clone(),
        path: c.path.clone(),
        rule: c.rule,
        level: c.level,
        placements: c.placements.iter().map(|p| (p.m, p.t)).collect(),
    }
}

/// Whether two inputs are the same but for the last bits of their numbers.
fn near(a: &FlatInput, b: &FlatInput) -> bool {
    let close = |x: f64, y: f64| (x - y).abs() <= p2(-30) * x.abs().max(1.0);
    let numbers = |i: &FlatInput| {
        let mut v = vec![i.level];
        for c in &i.path.commands {
            let points = match *c {
                PathCommand::MoveTo(a) | PathCommand::LineTo(a) => vec![a],
                PathCommand::QuadTo(a, b) => vec![a, b],
                PathCommand::CubicTo(a, b, c) => vec![a, b, c],
                PathCommand::Close => vec![],
            };
            v.extend(points.iter().flat_map(|p| [p.x, p.y]));
        }
        v.extend(i.placements.iter().flat_map(|(m, t)| [&m[..], t].concat()));
        v
    };
    let kinds = |i: &FlatInput| -> Vec<_> {
        let of = std::mem::discriminant::<PathCommand>;
        i.path.commands.iter().map(of).collect()
    };
    let (u, v) = (numbers(a), numbers(b));
    (&a.name, a.rule, kinds(a)) == (&b.name, b.rule, kinds(b))
        && u.len() == v.len()
        && u.iter().zip(&v).all(|(&x, &y)| close(x, y))
}

/// The fixture file equals what the reference writes now for the file's
/// inputs, and those are the inputs the kit lists: the ones by hand bit
/// for bit, the generated ones but for their last bits, because the
/// generator calls the host's sine, cosine and `exp2`, which differ
/// there between systems.
#[test]
fn flatten_fixture_is_reproducible() {
    let again = |cases: &[FlatCase]| -> Vec<FlatCase> {
        cases.iter().map(|c| expected_case(&input_of(c))).collect()
    };
    let now = fixture_file_text(&again(flatten_cases()), &again(clamp_cases()));
    let file = std::fs::read_to_string(fixture_path()).expect("fixtures/flatten.json");
    // As text, since a case may hold a NaN.
    let same = |c: &FlatCase, l: &FlatInput| {
        let of = |c: &FlatCase| fixture_text(std::slice::from_ref(c));
        assert_eq!(of(c), of(&expected_case(l)), "{}", l.name);
    };
    let listed = fixture_inputs();
    assert_eq!(flatten_cases().len(), listed.len());
    for (i, (c, l)) in flatten_cases().iter().zip(&listed).enumerate() {
        if i < by_hand_inputs().len() {
            same(c, l);
        } else if c.flat.is_ok() {
            assert!(near(&input_of(c), l), "{}: {c:?}\n{l:?}", l.name);
        }
    }
    for (c, l) in clamp_cases().iter().zip(&clamp_inputs()) {
        same(c, l);
    }
    assert!(
        now == file,
        "fixtures/flatten.json differs from the reference's output; regenerate it with \
         SPINEXT_WRITE_FLAT_FIXTURE=1 and the ignored test write_flatten_fixture"
    );
    assert!(file.len() < 300 * 1024, "{} bytes", file.len());
    // The compiled-in copy parses back to the same cases.
    let cases = flatten_cases();
    assert_eq!(
        cases.len(),
        by_hand_inputs().len() + spinext_testkit::flat::FIXTURE_GENERATED
    );
    assert_eq!(clamp_cases().len(), clamp_inputs().len());
    let mut tally = std::collections::BTreeMap::new();
    for c in cases {
        for p in &c.placements {
            let key = match &p.expected {
                ExpectedPlace::Accepted { .. } => "accepted".to_string(),
                ExpectedPlace::Empty => "empty".to_string(),
                ExpectedPlace::Failed(e) => format!("{e:?}"),
            };
            *tally.entry(key).or_insert(0usize) += 1;
        }
    }
    println!(
        "flatten.json: {} cases, {} bytes, placements {tally:?}",
        cases.len(),
        file.len()
    );
}

/// Writes `fixtures/flatten.json` from the reference (run on purpose).
#[test]
#[ignore = "writes fixtures/flatten.json; set SPINEXT_WRITE_FLAT_FIXTURE=1"]
fn write_flatten_fixture() {
    if std::env::var_os("SPINEXT_WRITE_FLAT_FIXTURE").is_none() {
        println!("set SPINEXT_WRITE_FLAT_FIXTURE=1 to write the file");
        return;
    }
    std::fs::write(fixture_path(), reference_fixture_text()).expect("writes the fixture");
}

/// A seeded fill near a limit: the path, its level and (M, t).
struct NearLimit {
    path: Path,
    m: [f64; 4],
    t: [f64; 2],
}

/// The box corners of a path under M without t: (min x', max x', min y',
/// max y').
fn placed_extent(path: &Path, m: [f64; 4]) -> [f64; 4] {
    let r = flatten_ref(path, FillRule::NonZero, 1.0).expect("flattens");
    let [x0, x1, y0, y1] = r.figures.expect("a box").bbox;
    let mut e = [
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ];
    for (x, y) in [(x0, y0), (x0, y1), (x1, y0), (x1, y1)] {
        let xp = (m[0] * x) + (m[1] * y);
        let yp = (m[2] * x) + (m[3] * y);
        e = [e[0].min(xp), e[1].max(xp), e[2].min(yp), e[3].max(yp)];
    }
    e
}

fn rot(theta: f64) -> [f64; 4] {
    let (s, c) = theta.sin_cos();
    [c, -s, s, c]
}

fn mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
    ]
}

/// The four kinds of near-limit fill.
fn near_limit(kind: usize, rng: &mut Rng) -> NearLimit {
    let lin = |rng: &mut Rng| {
        let sh = rng.uniform(-3.0, 3.0);
        mul(
            rot(rng.uniform(0.0, 6.3)),
            [1.0, sh, 0.0, rng.uniform(0.2, 1.0)],
        )
    };
    match kind {
        // Corners at G3's bound: the placed box scaled to just under
        // 2^16 px across and moved so a corner sits at the bound, nudged
        // by a few ulps.
        0 => {
            let size = rng.uniform(-4.0, 6.0).exp2();
            let centre = [rng.uniform(-1e4, 1e4), rng.uniform(-1e4, 1e4)];
            let path = random_path(rng, size, centre);
            let m0 = lin(rng);
            let e = placed_extent(&path, m0);
            let span = (e[1] - e[0]).max(e[3] - e[2]).max(1e-300);
            let k = (p2(16) - rng.uniform(0.125, 64.0)) / span;
            let m = m0.map(|v| v * k);
            let e = placed_extent(&path, m);
            let bound = p2(15) - 1.0 / 16.0;
            let mut t = [bound - e[1], -bound - e[2]];
            if rng.below(2) == 0 {
                t = [-bound - e[0], bound - e[3]];
            }
            for v in &mut t {
                for _ in 0..rng.below(4) {
                    *v = if rng.below(2) == 0 { up(*v) } else { down(*v) };
                }
            }
            NearLimit { path, m, t }
        }
        // |A| near 2^62: a path flat in y (|y| below g/8) or a single
        // point, with m01 (or every entry) close to 2^(18 − e).
        1 => {
            let h = rng.uniform(-20.0, 20.0).exp2();
            let single = rng.below(3) == 0;
            let mut path = Path::new();
            let e;
            if single {
                path.move_to(rng.uniform(-1.0, 1.0), rng.uniform(-1.0, 1.0));
                e = 0;
            } else {
                let big_e = h.log2().floor() as i32 + 1;
                e = big_e - 29;
                let d = p2(e) * rng.uniform(0.0, 0.124);
                path.move_to(-h, -d).line_to(h, d);
                if rng.below(2) == 0 {
                    path.quad_to(Point::new(0.0, -d), Point::new(-h * 0.5, d));
                }
                path.close();
            }
            let a = p2(18 - e)
                * (1.0 - rng.uniform(0.0, 1e-6))
                * if rng.below(2) == 0 { 1.0 } else { -1.0 };
            let m = if single {
                [
                    a,
                    a * rng.uniform(-1.0, 1.0),
                    -a * rng.uniform(0.0, 1.0),
                    a * 0.5,
                ]
            } else {
                [rng.uniform(-1.0, 1.0), a, 0.0, a * rng.uniform(-1.0, 1.0)]
            };
            let x = (m[0] * path_point(&path).x) + (m[1] * path_point(&path).y);
            let y = (m[2] * path_point(&path).x) + (m[3] * path_point(&path).y);
            NearLimit {
                path,
                m,
                t: [
                    -x + rng.uniform(-100.0, 100.0),
                    -y + rng.uniform(-100.0, 100.0),
                ],
            }
        }
        // Thin paths under strong stretch: G7's grid term near 2^−8 px.
        2 => {
            let l = rng.uniform(-6.0, 10.0).exp2();
            let w = l * rng.uniform(-14.0, -6.0).exp2();
            let core = random_path(rng, 1.0, [0.0, 0.0]);
            let r = rot(rng.uniform(0.0, 6.3));
            let shape = mul(r, [l, 0.0, 0.0, w]);
            let path = spinext_testkit::scene::map_points(&core, |p| {
                Point::new(
                    shape[0] * p.x + shape[1] * p.y,
                    shape[2] * p.x + shape[3] * p.y,
                )
            });
            // M = diag(a, b) R^T: the path's long side placed about
            // 2^13 px, its thin side stretched to about 2^14 px, so ‖M‖_F h
            // is about 2^14 l / w, around G7's bound 2^20.5 px.
            let a = rng.uniform(10.0, 13.0).exp2() / l;
            let b = rng.uniform(12.0, 14.0).exp2() / w;
            let m = mul([a, 0.0, 0.0, b], [r[0], r[2], r[1], r[3]]);
            NearLimit {
                path,
                m,
                t: [rng.uniform(-64.0, 64.0), rng.uniform(-64.0, 64.0)],
            }
        }
        // A path far from its origin, placed back near 0: G4's Σ near
        // 2^36 and C from a large cancellation.
        _ => {
            let far = rng.uniform(20.0, 37.0).exp2();
            let centre = [far * rng.uniform(-1.0, 1.0), far * rng.uniform(-1.0, 1.0)];
            let size = rng.uniform(0.0, 8.0).exp2();
            let path = random_path(rng, size, centre);
            let m = lin(rng).map(|v| v * rng.uniform(-1.0, 1.0).exp2());
            let o = [
                (m[0] * centre[0]) + (m[1] * centre[1]),
                (m[2] * centre[0]) + (m[3] * centre[1]),
            ];
            NearLimit {
                path,
                m,
                t: [
                    -o[0] + rng.uniform(-1.0, 1.0),
                    -o[1] + rng.uniform(-1.0, 1.0),
                ],
            }
        }
    }
}

fn path_point(p: &Path) -> Point {
    match p.commands[0] {
        PathCommand::MoveTo(q) => q,
        _ => unreachable!(),
    }
}

/// The two inferences on generated near-limit fills: G6 never refuses a
/// fill G2 to G5 accept, and every accepted fill's vertices satisfy
/// |X|, |Y| ≤ 2^20 − 1. Also the largest ratio of a vertex's error to ε.
#[test]
#[allow(clippy::needless_range_loop)]
fn inferences_on_near_limit_fills() {
    let started = Instant::now();
    let per_kind = 4000;
    let mut rng = Rng::new(0x0161_f3e0);
    let mut tally = [[0usize; 4]; 4];
    let mut worst_ratio = 0.0f64;
    let mut max_vertex = 0i32;
    let mut points = 0usize;
    for kind in 0..4 {
        for _ in 0..per_kind {
            let fill = near_limit(kind, &mut rng);
            if !fill.m.iter().chain(&fill.t).all(|v| v.is_finite()) {
                continue;
            }
            let s = level_for(frobenius(fill.m).max(1e-300));
            let Ok(flat) = flatten_ref(&fill.path, FillRule::NonZero, s) else {
                tally[kind][3] += 1;
                continue;
            };
            if flat.figures.is_none() || flat.points.len() > 1 << 16 {
                tally[kind][3] += 1;
                continue;
            }
            let c = checks(&flat, fill.m, fill.t);
            tally[kind][0] += 1;
            if c.g1 && c.g2 && c.g3 && c.g4 && c.g5 {
                tally[kind][1] += 1;
                assert_eq!(
                    c.g6,
                    Some(true),
                    "COUNTEREXAMPLE: G6 refuses a fill G2 to G5 accept: path {:?} M {:?} t {:?} \
                     level {s:?} rows {:?}",
                    fill.path,
                    fill.m,
                    fill.t,
                    c.rows
                );
            }
            if let Ok(Some(p)) = place_ref(&flat, fill.m, fill.t) {
                tally[kind][2] += 1;
                for v in vertices_ref(&flat, &p) {
                    let a = v[0].abs().max(v[1].abs());
                    assert!(
                        a < 1 << 20,
                        "COUNTEREXAMPLE: vertex {v:?} beyond 2^20 − 1: path {:?} M {:?} t {:?}",
                        fill.path,
                        fill.m,
                        fill.t
                    );
                    max_vertex = max_vertex.max(a);
                }
                points += flat.points.len();
                worst_ratio = worst_ratio.max(budget_ratio(&flat, fill.m, fill.t, &p));
            }
        }
    }
    println!(
        "inferences: per kind [fills, G2-G5 pass, accepted, skipped] {tally:?}; {points} points; \
         largest |X|, |Y| {max_vertex}; largest error / ε {worst_ratio:.4}; {:.1?}",
        started.elapsed()
    );
    for (kind, t) in tally.iter().enumerate() {
        assert!(t[1] > 0 && t[2] > 0, "kind {kind} exercised nothing: {t:?}");
    }
}

/// Every fixture case's accepted placements stay within ε (the writer
/// checks this too) and the by-hand cases are in the file.
#[test]
fn fixture_cases_match_the_reference() {
    let by_hand = by_hand_inputs().into_iter().map(|i| (i, flatten_cases()));
    let clamp = clamp_inputs().into_iter().map(|i| (i, clamp_cases()));
    for (input, cases) in by_hand.chain(clamp) {
        let want = expected_case(&input);
        let got = cases
            .iter()
            .find(|c| c.name == input.name)
            .unwrap_or_else(|| panic!("{} missing", input.name));
        // As text: NaN entries make the values unequal to themselves.
        assert_eq!(
            fixture_text(std::slice::from_ref(got)),
            fixture_text(&[want]),
            "{}",
            input.name
        );
    }
}

fn clamp_flat(name: &str) -> RefFlat {
    let input = clamp_inputs()
        .into_iter()
        .find(|i| i.name == name)
        .unwrap_or_else(|| panic!("no case {name}"));
    flatten_ref(&input.path, input.rule, input.level).expect("flattens")
}

/// F6's clamp on the clamp cases, against values worked by hand: y by
/// R19's weights at t = i/n, x by each f64 operation of R19's sums.
#[test]
fn clamp_cases_by_hand() {
    let x = 1.0e20;
    let (a, b) = (1i32 << 28, p2(43));

    // Quadratic, n = 3. y: 5/9 and 8/9, (5/9 − 1/2)·2^29 = 2^29/18 and
    // (8/9 − 1/2)·2^29 = 7·2^29/18, rounded. x: P_1 evaluates to
    // 1e20 + 2^14, one ulp, 2^43 grid steps; the clamp gives 0.
    let r = clamp_flat("clamp-quad-huge-x");
    let f = r.figures.unwrap();
    assert_eq!((f.origin, f.h, f.e), ([x, 0.5], 0.5, -29));
    assert_eq!(r.unrounded[1][0], x + p2(14));
    assert_eq!(rnd((r.unrounded[1][0] - x) * p2(29)), b);
    assert_eq!(
        r.points,
        vec![[0, -a], [0, 29_826_162], [0, 208_783_132], [0, a]]
    );
    assert_eq!(r.q_max, [0, 1 << 28]);

    // One coordinate differs (the control point's y 0.75): n = 2, P_1 =
    // (1e20, 0.625), inside the box, no clamp.
    let r = clamp_flat("clamp-quad-huge-x-inside");
    assert_eq!(r.figures.unwrap().e, -29);
    assert!(r.unrounded.iter().all(|p| p[0] == x));
    assert_eq!(r.points, vec![[0, -a], [0, 1 << 26], [0, a]]);

    // Cubic, n = 8, y = 3(1 − t)²t + t³ at t = i/8: 148/512, 224/512,
    // 252/512, 1/2, 260/512, 288/512, 364/512, each exact. x: P_1 and P_3
    // evaluate one ulp either side of 1e20; both clamp to 0.
    let r = clamp_flat("clamp-cubic-huge-x");
    let f = r.figures.unwrap();
    assert_eq!((f.origin, f.h, f.e), ([x, 0.5], 0.5, -29));
    assert_eq!(r.unrounded[1][0], x + p2(14));
    assert_eq!(r.unrounded[3][0], x - p2(14));
    let y = |n: i32| (n - 256) << 20;
    assert_eq!(
        r.points,
        [0, 148, 224, 252, 256, 260, 288, 364, 512]
            .map(|n| [0, y(n)])
            .to_vec()
    );
    assert_eq!(y(148), -113_246_208);

    // h = 0 with curves: m = 0, so n = 1; every q is 0.
    let r = clamp_flat("clamp-h-zero-curves");
    let f = r.figures.unwrap();
    assert_eq!((f.h, f.e, r.q_max), (0.0, 0, [0, 0]));
    assert_eq!(r.points, vec![[0, 0]; 3]);
    assert_eq!(r.subpath_ends, vec![3]);

    // g_x = +∞: h = 2^−501, e = −529, n = 5, P_1's x − 1e200 times 2^529
    // overflows; q_x is g_x(x_max) = 0. y: 0.32 and 0.48 of 2^−500.
    let r = clamp_flat("clamp-g-infinite");
    let f = r.figures.unwrap();
    assert_eq!((f.h, f.e), (p2(-501), -529));
    assert!(r.unrounded[1][0] > 1.0e200);
    assert_eq!((r.unrounded[1][0] - 1.0e200) * p2(529), f64::INFINITY);
    let (c, d) = (-96_636_764, -10_737_418);
    assert_eq!(
        r.points,
        vec![[0, -a], [0, c], [0, d], [0, d], [0, c], [0, -a]]
    );

    // Each placement is accepted and within ε of the clamped points.
    for case in clamp_cases() {
        for p in &case.placements {
            assert!(
                matches!(p.expected, ExpectedPlace::Accepted { .. }),
                "{}: {:?}",
                case.name,
                p.expected
            );
        }
    }
}
