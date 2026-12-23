// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/027 step s0: paths without curves held once for every level.
//!
//! **The claim of section 1**, on `spinext-core` as it is (these run
//! today): for a path without a curve command, `flatten` at S =
//! `f64::MAX` gives what it gives at every level, and placing under S,
//! with G2's refusal made by the caller, is placing at the level.
//!
//! - `shared_flat_is_the_flat_of_every_level`: hand-made paths at the
//!   extremes of R19b, at every power of two an `f64` holds, field by
//!   field, errors included.
//! - `shared_flat_is_the_flat_of_every_level_seeded`: seeded paths over
//!   the whole range of scales, at seeded levels.
//! - `segment_limit_does_not_read_the_level`: 2^20 and 2^20 + 1 lines.
//! - `placing_under_s_is_placing_at_the_level`,
//!   `caller_refusal_by_hand`: outcomes of placing.
//! - `curves_do_read_the_level`: the claim is not vacuous.
//! - `no_frame_level_is_s`.
//!
//! **The layer** (section 2), against [`Stub`], a `FlatRenderer` that
//! logs its calls, keeps what each raster holds, fails on demand, and
//! panics when a flat is released while a frame can still use it or is
//! released twice. All but `default_layer_is_today` are ignored until
//! step sl0 is built (`#[ignore = "sl0"]`).
//!
//! - The request: `one_upload_serves_three_levels`,
//!   `witness_not_at_s_is_refused`, `two_entries_in_one_frame`,
//!   `held_both_ways_is_no_conflict`, `panics_with_the_setting_off`,
//!   `panics_without_begin_frame`, `refusal_is_the_callers`,
//!   `first_of_two_shared_paths_is_placed`.
//! - What is held: `level_change_leaves_shared_flats`,
//!   `scene_of_lines_only`, `take_all_flats_order`,
//!   `forget_all_forgets_shared_flats`, `failed_commits_change_nothing`,
//!   `abandon_drops_pending_shared_uploads`.
//! - The setting: `setting_reads_back_and_survives`,
//!   `going_on_leaves_the_levels_flats`,
//!   `going_off_retires_every_shared_flat`,
//!   `set_shared_levels_panics_inside_a_frame`, and with it off nothing
//!   is counted, held or removed that is not today:
//!   `default_layer_is_today`, `off_is_today`.
//! - The cap: `cap_counts_the_commits_uploads`,
//!   `cap_acts_only_at_a_level_change`, `cap_acts_at_a_swap`,
//!   `cap_keeps_what_placed_misses_name`, `cap_at_a_plain_commit`,
//!   `thinned_bytes_leave_the_sum`, `client_that_mints_paths`.
//! - `model_and_twin`: seeded operations on a layer with sharing against
//!   [`Model`], written from section 2's text, and against a second layer
//!   without sharing whose rasters must be equal.
//!
//! Each test's comment names the mutations it is meant to catch. Where
//! the design's text leaves the behaviour open, the reading a check
//! depends on is marked `READING`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use spinext_core::flat::{CheckedFlat, CheckedPlaced, FlatFigures, place_figures};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, Fill, FillRule, FlatPath, Frame, Intermediates, Path, Placed, Point, PreparedFill,
    RasterBytes, RasterId, RasterValue, Refusal, Renderer, Target, TileSize, TimelineValue,
    Transform, flatten, prepare, transform_flat,
};
use spinext_retain::{CommittedFlats, FlatRef, Flats, Layer, Make, SHARED_LEVEL, Want};

// ---------------------------------------------------------------------
// Seeded randomness and floats.

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value in `0..n`.
    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 33) % n
    }

    /// A value in `lo..=hi`.
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1) as u64) as i32
    }

    /// A value in [−1, 1).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / p2(52) - 1.0
    }
}

/// 2^j, for −1074 ≤ j ≤ 1023.
fn p2(j: i32) -> f64 {
    assert!((-1074..=1023).contains(&j), "2^{j}");
    if j >= -1022 {
        f64::from_bits(((j + 1023) as u64) << 52)
    } else {
        f64::from_bits(1 << (j + 1074))
    }
}

/// The next f64 above and below `x`, for `x` finite and positive.
fn up(x: f64) -> f64 {
    f64::from_bits(x.to_bits() + 1)
}
fn down(x: f64) -> f64 {
    f64::from_bits(x.to_bits() - 1)
}

// ---------------------------------------------------------------------
// Section 1: the claim on `spinext-core`.

/// Whether two flat paths are equal bit for bit in every field but the
/// level. Both are taken apart, so a new field does not go unnoticed.
fn same_flat(a: &FlatPath, b: &FlatPath) -> Result<(), String> {
    let parts = |f: &FlatPath| {
        let FlatPath {
            rule,
            level: _,
            bbox,
            origin,
            half_extent,
            exp,
            q_max,
            points: _,
            subpath_ends: _,
        } = *f;
        (
            rule,
            bbox.map(f64::to_bits),
            origin.map(f64::to_bits),
            half_extent.to_bits(),
            exp,
            q_max,
        )
    };
    if parts(a) != parts(b) {
        return Err(format!("fields: {:?} and {:?}", parts(a), parts(b)));
    }
    if a.points != b.points {
        return Err("points".to_owned());
    }
    if a.subpath_ends != b.subpath_ends {
        return Err("subpath_ends".to_owned());
    }
    Ok(())
}

/// The same for two paths' figures.
fn same_figures(a: &FlatFigures, b: &FlatFigures) -> Result<(), String> {
    let parts = |f: &FlatFigures| {
        let FlatFigures {
            rule,
            level: _,
            bbox,
            origin,
            half_extent,
            exp,
            q_max,
            empty,
            segments,
            subpaths,
            stored_box,
            lx,
            ly,
        } = *f;
        (
            (rule, exp, q_max, empty, segments, subpaths),
            (stored_box, lx, ly),
            bbox.map(f64::to_bits),
            origin.map(f64::to_bits),
            half_extent.to_bits(),
        )
    };
    if parts(a) == parts(b) {
        Ok(())
    } else {
        Err(format!("figures: {:?} and {:?}", parts(a), parts(b)))
    }
}

/// `path` at S against `path` at `level`: the same error, or flats and
/// figures equal but for the level, each carrying its own.
fn check_level(path: &Path, at_s: &Result<CheckedFlat, Error>, level: f64, what: &str) {
    let at_level = flatten(path, FillRule::EvenOdd, level).and_then(CheckedFlat::new);
    match (at_s, &at_level) {
        (Ok(s), Ok(l)) => {
            assert_eq!(s.figures().level.to_bits(), SHARED_LEVEL.to_bits());
            assert_eq!(l.figures().level.to_bits(), level.to_bits());
            assert_eq!(same_flat(s.path(), l.path()), Ok(()), "{what}: {level:e}");
            assert_eq!(
                same_figures(s.figures(), l.figures()),
                Ok(()),
                "{what}: {level:e}"
            );
        }
        (Err(s), Err(l)) => assert_eq!(s, l, "{what}: {level:e}"),
        (s, l) => panic!(
            "{what}: at S {:?}, at {level:e} {:?}",
            s.as_ref().map(|_| ()),
            l.as_ref().map(|_| ())
        ),
    }
}

fn at_s(path: &Path) -> Result<CheckedFlat, Error> {
    flatten(path, FillRule::EvenOdd, SHARED_LEVEL).and_then(CheckedFlat::new)
}

/// A polyline through `pts`, its subpath closed.
fn polygon(pts: &[(f64, f64)]) -> Path {
    let mut p = Path::new();
    for (i, &(x, y)) in pts.iter().enumerate() {
        if i == 0 {
            p.move_to(x, y);
        } else {
            p.line_to(x, y);
        }
    }
    p.close();
    p
}

/// Paths without curves at R19b's extremes, each with the outcome
/// `flatten` has at any level: `None` when it succeeds.
fn extremes() -> Vec<(&'static str, Path, Option<Error>)> {
    let out = Some(Error::ExtentOutOfRange);
    let mut list = Vec::new();
    let mut add = |name, path, want| list.push((name, path, want));
    add("empty", Path::new(), None);
    add("one MoveTo", polygon(&[(3.0, -7.0)]), None);
    let mut p = Path::new();
    p.move_to(1.0, 1.0)
        .move_to(2.0, 5.0)
        .close()
        .move_to(-1.0, 0.0);
    add("one-vertex subpaths only", p, None);
    let mut p = Path::new();
    p.move_to(1.0, 1.0)
        .move_to(0.0, 0.0)
        .line_to(4.0, 0.0)
        .line_to(0.0, 3.0)
        .move_to(5.0, 5.0)
        .move_to(6.0, 6.0)
        .line_to(7.0, 6.5)
        .close();
    add("one-vertex subpaths between others", p, None);
    add("two vertices", polygon(&[(0.0, 0.0), (1.0, 1.0)]), None);
    add("coincident (h = 0)", polygon(&[(0.1, 0.3); 4]), None);
    add(
        "coincident, huge (h = 0)",
        polygon(&[(p2(900), 0.0); 3]),
        None,
    );
    add(
        "negative zeros",
        polygon(&[(-0.0, 0.0), (0.0, -0.0), (-0.0, -0.0)]),
        None,
    );
    add(
        "zeros of both signs in a box",
        polygon(&[(-0.0, 1.0), (1.0, -0.0), (0.0, 0.0)]),
        None,
    );
    add(
        "collinear, doubled back",
        polygon(&[(0.0, 0.0), (3.0, 1.0), (6.0, 2.0), (3.0, 1.0)]),
        None,
    );
    add(
        "flat in y",
        polygon(&[(0.1, 0.7), (0.2, 0.7), (0.9, 0.7)]),
        None,
    );
    // h = 2^-960 exactly, and the largest h below it.
    let h = p2(-960);
    add(
        "h at F5's low end",
        polygon(&[(-h, 0.0), (h, 0.0), (0.0, h)]),
        None,
    );
    let l = down(h);
    add(
        "h under F5's low end",
        polygon(&[(-l, 0.0), (l, 0.0), (0.0, l)]),
        out,
    );
    let t = f64::from_bits(1);
    add(
        "subnormal box",
        polygon(&[(0.0, 0.0), (4.0 * t, 0.0), (0.0, 2.0 * t)]),
        out,
    );
    // The largest h below 2^960, and 2^960.
    let h = down(p2(960));
    add(
        "h at F5's high end",
        polygon(&[(-h, 0.0), (h, 0.0), (0.0, h)]),
        None,
    );
    let h = p2(960);
    add(
        "h over F5's high end",
        polygon(&[(-h, 0.0), (h, 0.0), (0.0, h)]),
        out,
    );
    add(
        "f64::MAX",
        polygon(&[(-f64::MAX, 0.0), (f64::MAX, 1.0), (0.0, 3.0)]),
        out,
    );
    // h just below and at a power of two: e steps.
    add(
        "h under a power of two",
        polygon(&[(-down(8.0), 0.0), (down(8.0), 1.0), (0.0, 2.0)]),
        None,
    );
    add(
        "h at a power of two",
        polygon(&[(-8.0, 0.0), (8.0, 1.0), (0.0, 2.0)]),
        None,
    );
    // A small box far from zero: the origin rounds.
    let far = p2(40) + 0.1;
    add(
        "far from zero",
        polygon(&[(far, -far), (far + 0.3, -far), (far, 0.7 - far)]),
        None,
    );
    // Grid ties: with h = 2^28 and e = 0, stored points are the
    // rounded coordinates.
    let g = p2(28);
    add(
        "grid ties",
        polygon(&[(-g, -g), (g, -0.5), (0.5, g), (-1.5, 2.5), (7.25, 0.75)]),
        None,
    );
    let mut p = Path::new();
    p.move_to(0.0, 0.0).line_to(f64::NAN, 1.0);
    add("NaN", p, Some(Error::NonFinitePoint { command: 1 }));
    let mut p = Path::new();
    p.move_to(0.0, f64::INFINITY);
    add("infinity", p, Some(Error::NonFinitePoint { command: 0 }));
    let mut p = Path::new();
    p.line_to(0.0, 1.0);
    add(
        "no MoveTo",
        p,
        Some(Error::PathGrammar {
            command: 0,
            error: spinext_core::PathGrammarError::DrawingWithoutMoveTo,
        }),
    );
    let mut p = Path::new();
    p.move_to(0.0, 1.0).close().line_to(1.0, 1.0);
    add(
        "line after Close",
        p,
        Some(Error::PathGrammar {
            command: 2,
            error: spinext_core::PathGrammarError::CommandAfterClose,
        }),
    );
    list
}

/// Every path of [`extremes`] at S has the outcome the table gives it,
/// and equals its flat at each of the 2,098 powers of two an `f64` holds
/// (every level `begin_frame` can give), S's own neighbour, and levels
/// that are no power of two; its stored points are its `MoveTo` and
/// `LineTo` commands.
///
/// Catches: S not a level F1 accepts; a rule of `flatten` or
/// `validate_flat` that reads the level for a line.
#[test]
fn shared_flat_is_the_flat_of_every_level() {
    assert_eq!(SHARED_LEVEL.to_bits(), f64::MAX.to_bits(), "Q5");
    let mut levels: Vec<f64> = (-1074..=1023).map(p2).collect();
    levels.extend([down(f64::MAX), 0.1, 3.0, 1e300, up(p2(-1074))]);
    for (what, path, want) in extremes() {
        let s = at_s(&path);
        assert_eq!(s.as_ref().err(), want.as_ref(), "{what}");
        if let Ok(s) = &s {
            let points = path
                .commands
                .iter()
                .filter(|c| !matches!(c, spinext_core::PathCommand::Close))
                .count();
            assert_eq!(s.path().points.len(), points, "{what}: stored points");
        }
        for &level in &levels {
            check_level(&path, &s, level, what);
        }
    }
}

/// A seeded path without curves: 0 to 5 subpaths of 1 to 12 points about
/// a centre, at a scale of 2^`scale`; coincident points, coordinates
/// shared with the last point, zeros of both signs, some subpaths closed.
fn seeded_path(rng: &mut Rng, scale: i32) -> Path {
    let s = p2(scale);
    // The centre is up to 2^12 box sizes away.
    let far = if rng.below(2) == 0 {
        p2(rng.range(0, 12))
    } else {
        1.0
    };
    let (cx, cy) = (rng.unit() * s * far, rng.unit() * s * far);
    let mut path = Path::new();
    for _ in 0..rng.below(6) {
        let (mut x, mut y) = (cx + rng.unit() * s, cy + rng.unit() * s);
        path.move_to(x, y);
        for _ in 0..rng.below(12) {
            match rng.below(8) {
                0 => {}
                1 => x = cx + rng.unit() * s,
                2 => y = cy + rng.unit() * s,
                3 => (x, y) = (0.0, -0.0),
                _ => (x, y) = (cx + rng.unit() * s, cy + rng.unit() * s),
            }
            path.line_to(x, y);
        }
        if rng.below(2) == 0 {
            path.close();
        }
    }
    path
}

/// Seeded paths at scales over the whole range of an `f64`, each at 40
/// seeded levels (powers of two, and any finite positive bits).
///
/// Catches: as the last, for paths not chosen by hand.
#[test]
fn shared_flat_is_the_flat_of_every_level_seeded() {
    let paths = if cfg!(debug_assertions) {
        2_000
    } else {
        20_000
    };
    let mut rng = Rng(27);
    let (mut held, mut refused) = (0, 0);
    for i in 0..paths {
        // Three in four within F5's range, the rest anywhere.
        let scale = if i % 4 != 0 {
            rng.range(-900, 900)
        } else {
            rng.range(-1074, 1010)
        };
        let path = seeded_path(&mut rng, scale);
        let s = at_s(&path);
        match &s {
            Ok(_) => held += 1,
            Err(Error::ExtentOutOfRange) => refused += 1,
            Err(e) => panic!("path {i}: {e}"),
        }
        for j in 0..40 {
            let level = if j % 4 != 0 {
                p2(rng.range(-1074, 1023))
            } else {
                // Below the bits of +∞, above those of 0.
                f64::from_bits(1 + rng.next() % 0x7fef_ffff_ffff_ffff)
            };
            check_level(&path, &s, level, &format!("path {i}"));
        }
    }
    assert!(held > paths / 2, "{held} of {paths} flattened");
    assert!(refused > paths / 200, "{refused} of {paths} out of range");
}

/// 2^20 stored segments pass at every level and 2^20 + 1 give R21's
/// error with the same count.
#[test]
fn segment_limit_does_not_read_the_level() {
    let lines = |n: usize| {
        let mut p = Path::new();
        for i in 0..n {
            let (x, y) = ((i % 1021) as f64, (i % 509) as f64);
            if i == 0 {
                p.move_to(x, y);
            } else {
                p.line_to(x, y);
            }
        }
        p
    };
    for (n, want) in [
        (1 << 20, None),
        (
            (1 << 20) + 1,
            Some(Error::TooManySegments {
                count: (1 << 20) + 1,
            }),
        ),
    ] {
        let path = lines(n);
        let s = at_s(&path);
        assert_eq!(s.as_ref().err(), want.as_ref(), "{n} lines");
        for level in [p2(-1074), 1.0, p2(1023)] {
            check_level(&path, &s, level, &format!("{n} lines"));
        }
    }
}

/// Curved paths do depend on the level: at S an ordinary curve is F2's
/// error, and at two levels its stored points differ. Without this the
/// comparisons above could pass on a `flatten` that ignores its level.
#[test]
fn curves_do_read_the_level() {
    let path = path_of(CURVED);
    assert!(matches!(at_s(&path), Err(Error::TooManySegments { .. })));
    let [a, b] =
        [2.0, 64.0].map(|l| flatten(&path, FillRule::NonZero, l).expect("an ordinary curve"));
    assert!(same_flat(&a, &b).is_err(), "levels 2 and 64");
}

/// ‖M‖_F as R19b's G2 writes it.
fn norm_of(m: Transform) -> f64 {
    (((m.m00 * m.m00) + (m.m01 * m.m01)) + ((m.m10 * m.m10) + (m.m11 * m.m11))).sqrt()
}

/// What section 1 asks of the caller of a flat at any level: place, then
/// refuse a fill not empty whose ‖M‖_F exceeds the frame's `level`.
fn place_for_level(
    f: &FlatFigures,
    m: Transform,
    t: [f64; 2],
    level: f64,
) -> Result<Placed, Error> {
    let placed = place_figures(f, m, t)?;
    if !f.empty && norm_of(m) > level {
        return Err(Error::Refused(Refusal::Level));
    }
    Ok(placed)
}

/// How a placement came out, for the counts below.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Outcome {
    /// Placed, equal at both.
    Placed,
    /// Refused by the caller alone: placing under S succeeded.
    ByCaller,
    /// Refused by a check that does not read the level.
    ByPlacing,
    /// Not finite.
    Error,
}

/// Placing the flat at S for `level` against placing the flat at
/// `level`: `Ok` with the same integers and the same `CheckedPlaced`, or
/// refused by both, or the same error. When both refuse, the kinds may
/// differ in one way only: today's is `Level` (G2 is checked before G3 to
/// G7), the shared one names a later check. The caller takes R19 either
/// way.
fn check_placing(s: &CheckedFlat, l: &CheckedFlat, m: Transform, t: [f64; 2]) -> Outcome {
    let level = l.figures().level;
    let what = format!("{m:?} {t:?} at {level:e}");
    let today = place_figures(l.figures(), m, t);
    match (today, place_for_level(s.figures(), m, t, level)) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a, b, "{what}");
            assert_eq!(
                CheckedPlaced::new(l.figures(), a),
                CheckedPlaced::new(s.figures(), b),
                "{what}: the witness"
            );
            assert_eq!(
                transform_flat(l.path(), &a),
                transform_flat(s.path(), &b),
                "{what}: the fill"
            );
            Outcome::Placed
        }
        (Err(Error::Refused(a)), Err(Error::Refused(b))) => {
            assert!(a == b || a == Refusal::Level, "{what}: {a:?} and {b:?}");
            if place_figures(s.figures(), m, t).is_ok() {
                assert_eq!((a, b), (Refusal::Level, Refusal::Level), "{what}");
                Outcome::ByCaller
            } else {
                Outcome::ByPlacing
            }
        }
        (Err(a), Err(b)) => {
            assert_eq!(a, b, "{what}");
            Outcome::Error
        }
        (a, b) => panic!("{what}: at the level {a:?}, shared {b:?}"),
    }
}

/// Seeded paths, levels and transforms, the norm in the level's band, at
/// it, one step over it and far over it, translations past G3 and G4,
/// entries whose squares overflow or vanish, and entries not finite.
///
/// Catches (in the caller's helper, which the builder of s1 writes
/// again): the check left out; `>=` for `>`; the check against S; a norm
/// by another grouping.
#[test]
fn placing_under_s_is_placing_at_the_level() {
    let cases = if cfg!(debug_assertions) {
        20_000
    } else {
        200_000
    };
    let mut rng = Rng(2701);
    let mut counts: BTreeMap<Outcome, usize> = BTreeMap::new();
    for i in 0..cases {
        // Most where squares neither overflow nor vanish.
        let scale = if i % 8 != 0 {
            rng.range(-400, 400)
        } else {
            rng.range(-900, 900)
        };
        let path = seeded_path(&mut rng, scale);
        // Boxes of 2^-6 to 2^18 pixels: G3's end is 2^15.
        let level = p2(-scale + rng.range(-6, 18));
        let Ok(s) = at_s(&path) else { continue };
        let l = flatten(&path, FillRule::EvenOdd, level)
            .and_then(CheckedFlat::new)
            .expect("flattens as at S");
        let mut m = [rng.unit(), rng.unit(), rng.unit(), rng.unit()].map(|v| v * level);
        match rng.below(12) {
            // ‖M‖_F the level exactly, and the next f64 above.
            0 => m = [level, 0.0, 0.0, 0.0],
            1 => m = [0.0, up(level), 0.0, 0.0],
            2 => m = m.map(|v| v * 3.0),
            3 => m = [0.0, -0.0, 0.0, 0.0],
            4 => m[rng.below(4) as usize] = p2(rng.range(-1074, 1023)),
            5 => {
                m[rng.below(4) as usize] =
                    [f64::NAN, f64::INFINITY, -f64::INFINITY][rng.below(3) as usize];
            }
            _ => m = m.map(|v| v * 0.5),
        }
        let mut t = [rng.unit(), rng.unit()].map(|v| v * 64.0);
        match rng.below(12) {
            0 => t[0] = 32767.0 + rng.unit() * 2.0,
            1 => t[1] = p2(rng.range(10, 1023)),
            2 => t[0] = f64::NAN,
            _ => {}
        }
        let m = Transform::new(m[0], m[1], m[2], m[3]);
        *counts.entry(check_placing(&s, &l, m, t)).or_default() += 1;
    }
    for kind in [
        Outcome::Placed,
        Outcome::ByCaller,
        Outcome::ByPlacing,
        Outcome::Error,
    ] {
        let n = counts.get(&kind).copied().unwrap_or(0);
        assert!(n > cases / 100, "{kind:?}: {n} of {cases}: {counts:?}");
    }
}

/// The edges by hand, at level 2: a norm of exactly 2 is placed and the
/// next f64 above is refused, by the caller alone; an empty path passes
/// under any finite M (G1 alone), a path of one `MoveTo` does not; a norm
/// that overflows is refused under S by G2 itself.
///
/// Catches: the caller's check made before `place_figures`, or without
/// the `empty` test.
#[test]
fn caller_refusal_by_hand() {
    let diag = |v: f64| Transform::new(v, 0.0, 0.0, 0.0);
    let one = polygon(&[(3.0, -7.0)]);
    let line = polygon(&[(0.0, 0.0), (3.0, 1.0), (1.0, 4.0)]);
    let cases = [
        ("at the level", &line, diag(2.0), Outcome::Placed),
        ("over it", &line, diag(up(2.0)), Outcome::ByCaller),
        ("empty, over it", &Path::new(), diag(9.0), Outcome::Placed),
        ("one MoveTo", &one, diag(9.0), Outcome::ByCaller),
        ("overflow", &line, diag(1e200), Outcome::ByPlacing),
        ("not finite", &Path::new(), diag(f64::NAN), Outcome::Error),
    ];
    for (what, path, m, want) in cases {
        let s = at_s(path).expect("flattens");
        let l = flatten(path, FillRule::EvenOdd, 2.0)
            .and_then(CheckedFlat::new)
            .expect("flattens");
        assert_eq!(check_placing(&s, &l, m, [0.0, 0.25]), want, "{what}");
    }
}

/// `begin_frame` gives a power of two for every norm it takes, the
/// largest included, so no frame's level is S.
#[test]
fn no_frame_level_is_s() {
    for norm in [f64::from_bits(1), 1.0, up(p2(1022)), p2(1023)] {
        let level = L::new().begin_frame(norm);
        let j = (-1074..=1023).find(|&j| p2(j).to_bits() == level.to_bits());
        assert!(j.is_some(), "norm {norm:e}: {level:e} is no power of two");
        assert!(level < SHARED_LEVEL, "norm {norm:e}");
    }
    assert!((-1074..=1023).all(|j| p2(j) != SHARED_LEVEL));
}

// ---------------------------------------------------------------------
// The stub renderer.

/// One call the stub received, releases of rasters left out: their order
/// is a hash map's.
#[derive(Clone, Debug, PartialEq)]
enum Call {
    /// `upload_flat` of a path at this level.
    Upload(f64),
    /// `rasterize_all` of this many fills.
    RasterizeAll(usize),
    /// The placed batch's handles.
    Placed(Vec<FlatId>),
    /// `flat_bytes`.
    FlatBytes(FlatId),
    /// `release_flat`.
    ReleaseFlat(FlatId),
}

/// A renderer that issues ids 0, 1, 2, ... of each kind, never twice;
/// keeps each raster's fill; and fails one call on demand. A frame that
/// names a flat can use it until the value of the frame's render
/// completes: a release before that panics.
#[derive(Default)]
struct Stub {
    next_raster: u32,
    rasters: BTreeMap<RasterId, PreparedFill>,
    next_flat: u32,
    flats: BTreeMap<FlatId, FlatPath>,
    /// Every flat's `flat_bytes`, kept after its release.
    bytes: BTreeMap<FlatId, u64>,
    /// The value of the last frame that names each flat.
    used: BTreeMap<FlatId, u64>,
    log: RefCell<Vec<Call>>,
    /// Fail the upload call after this many more.
    fail_upload_in: Option<usize>,
    fail_rasterize_all: bool,
    fail_placed: bool,
    issued: u64,
    completed: u64,
}

impl Stub {
    fn new_raster(&mut self, fill: PreparedFill) -> RasterId {
        let id = RasterId(self.next_raster);
        self.next_raster += 1;
        self.rasters.insert(id, fill);
        id
    }

    fn ids(&self) -> BTreeSet<FlatId> {
        self.flats.keys().copied().collect()
    }

    /// The flats held that were flattened at S.
    fn shared_ids(&self) -> BTreeSet<FlatId> {
        self.flats
            .iter()
            .filter(|(_, f)| f.level.to_bits() == SHARED_LEVEL.to_bits())
            .map(|(&id, _)| id)
            .collect()
    }

    fn sum(&self, ids: &BTreeSet<FlatId>) -> u64 {
        ids.iter().map(|id| self.bytes[id]).sum()
    }

    fn no_failure(&mut self) {
        self.fail_upload_in = None;
        self.fail_rasterize_all = false;
        self.fail_placed = false;
    }

    fn releases(&self) -> Vec<FlatId> {
        self.log
            .borrow()
            .iter()
            .filter_map(|c| match c {
                Call::ReleaseFlat(id) => Some(*id),
                _ => None,
            })
            .collect()
    }
}

/// The stub's `flat_bytes`: the arena's words, and a part that depends on
/// the handle, so that a sum must come from the renderer's values and not
/// from the figures.
fn bytes_of(f: &FlatPath, id: FlatId) -> u64 {
    let subpaths = CheckedFlat::new(f.clone())
        .expect("valid")
        .figures()
        .subpaths;
    8 * f.segment_count() as u64 + 4 * u64::from(subpaths) + u64::from(id.0 % 5)
}

impl Renderer for Stub {
    fn name(&self) -> &str {
        "stub"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        Ok(self.new_raster(fill.clone()))
    }

    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        self.log.get_mut().push(Call::RasterizeAll(fills.len()));
        if self.fail_rasterize_all {
            return Err(Error::TooManySegments { count: 0 });
        }
        Ok(fills.iter().map(|f| self.new_raster(f.clone())).collect())
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.rasters
            .remove(&raster)
            .map(|_| ())
            .ok_or(Error::UnknownRaster {
                raster,
                instance: None,
            })
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        panic!("the layer reads no raster value")
    }

    fn render(
        &mut self,
        _frame: &Frame,
        _tile: TileSize,
        _target: &mut Target,
    ) -> Result<(), Error> {
        panic!("the layer renders nothing")
    }
}

impl Intermediates for Stub {
    fn completed(&self) -> TimelineValue {
        TimelineValue::new(self.completed)
    }

    fn ready_at(&self, _raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        Ok(Some(TimelineValue::ZERO))
    }

    fn wait_until(&self, _value: TimelineValue) {
        panic!("the layer never waits")
    }

    fn bytes(&self, _raster: RasterId) -> Result<RasterBytes, Error> {
        Ok(RasterBytes {
            bytes: 0,
            exact: true,
        })
    }
}

impl FlatRenderer for Stub {
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error> {
        self.log.get_mut().push(Call::Upload(flat.level));
        if let Some(n) = self.fail_upload_in {
            self.fail_upload_in = n.checked_sub(1);
            if n == 0 {
                return Err(Error::FlatIdsExhausted);
            }
        }
        let id = FlatId(self.next_flat);
        self.next_flat += 1;
        self.bytes.insert(id, bytes_of(flat, id));
        self.flats.insert(id, flat.clone());
        Ok(id)
    }

    fn rasterize_placed(&mut self, _flat: FlatId, _placed: &Placed) -> Result<RasterId, Error> {
        panic!("the layer rasterizes placed misses in batches")
    }

    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        self.log
            .get_mut()
            .push(Call::Placed(fills.iter().map(|f| f.0).collect()));
        if self.fail_placed {
            return Err(Error::PlacedOutOfRange);
        }
        let mut made = Vec::new();
        for (id, placed) in fills {
            let flat = self.flats.get(id).ok_or(Error::UnknownFlat(*id))?;
            made.push(transform_flat(flat, placed));
            self.used.insert(*id, self.issued + 1);
        }
        Ok(made.into_iter().map(|f| self.new_raster(f)).collect())
    }

    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error> {
        self.log.get_mut().push(Call::ReleaseFlat(flat));
        assert!(
            self.flats.remove(&flat).is_some(),
            "{flat:?} released twice"
        );
        let used = self.used.get(&flat).copied().unwrap_or(0);
        assert!(
            used <= self.completed,
            "{flat:?} released at {} while frame {used} can use it",
            self.completed
        );
        Ok(())
    }

    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error> {
        self.log.borrow_mut().push(Call::FlatBytes(flat));
        match self.flats.contains_key(&flat) {
            true => Ok(self.bytes[&flat]),
            false => Err(Error::UnknownFlat(flat)),
        }
    }
}

// ---------------------------------------------------------------------
// Frames.

type L = Layer<u32>;

/// Path ids from here on have a curve; those below have none.
const CURVED: u64 = 1_000_000;

/// Path `id`: lines only, of 3 to 19 vertices and at times a second
/// subpath, or, from [`CURVED`], a triangle with one side a curve.
fn path_of(id: u64) -> Path {
    if id >= CURVED {
        let s = 12.0 + 3.0 * (id - CURVED) as f64;
        let mut p = Path::new();
        p.move_to(0.0, 0.0)
            .line_to(s, 0.0)
            .quad_to(Point::new(s, s), Point::new(0.0, s))
            .close();
        return p;
    }
    let (n, r) = (3 + id % 17, 2.0 + (id % 29) as f64);
    let ring: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            (r * a.cos(), r * a.sin())
        })
        .collect();
    let mut p = polygon(&ring);
    if id % 3 == 1 {
        p.move_to(0.5, 0.5).line_to(1.5, 0.75).line_to(0.25, 1.5);
    }
    p
}

/// The flat of path `id` at `level`, with its witness.
fn checked(id: u64, level: f64) -> Result<CheckedFlat, Error> {
    CheckedFlat::new(flatten(&path_of(id), FillRule::NonZero, level)?)
}

/// `flat_bytes` of path `id` at S should the stub give it handle `flat`.
fn shared_bytes_of(id: u64, flat: u32) -> u64 {
    bytes_of(
        checked(id, SHARED_LEVEL).expect("flattens").path(),
        FlatId(flat),
    )
}

/// Which entry a request takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Via {
    /// `request_flat_shared`.
    Shared,
    /// `request_flat_checked`.
    Checked,
    /// `request_flat`.
    Plain,
}

/// One request of path `id`, counting the calls of its closure.
fn ask(
    flats: &mut Flats<'_>,
    id: u64,
    via: Via,
    makes: &mut usize,
) -> Result<(FlatRef, FlatFigures), Error> {
    match via {
        Via::Shared => flats.request_flat_shared(id, || {
            *makes += 1;
            checked(id, SHARED_LEVEL)
        }),
        Via::Checked => flats.request_flat_checked(id, |level| {
            *makes += 1;
            checked(id, level)
        }),
        Via::Plain => flats.request_flat(id, |level| {
            *makes += 1;
            flatten(&path_of(id), FillRule::NonZero, level)
        }),
    }
}

/// A transform of norm just under `norm`, and the translation of every
/// placement here.
fn transform(norm: f64) -> Transform {
    Transform::new(0.6 * norm, -0.3 * norm, 0.3 * norm, 0.6 * norm)
}
const T: [f64; 2] = [3.0, 0.25];

/// The placement of figures at `norm`, which fits the frame's level.
fn placed_at(fig: &FlatFigures, norm: f64, level: f64) -> CheckedPlaced {
    let p = place_for_level(fig, transform(norm), T, level).expect("places");
    CheckedPlaced::new(fig, p).expect("in range")
}

/// What one committed frame gave, in request order.
#[derive(Debug)]
struct Out {
    level: f64,
    refs: Vec<FlatRef>,
    figs: Vec<FlatFigures>,
    makes: usize,
    flats: CommittedFlats,
    fills: Vec<PreparedFill>,
}

/// A layer and its stub.
struct World {
    layer: L,
    r: Stub,
    key: u32,
}

impl World {
    /// A layer as `Layer::new` makes it.
    fn new() -> World {
        World {
            layer: L::new(),
            r: Stub::default(),
            key: 0,
        }
    }

    /// A layer with sharing on under `cap`, at levels kept `kept`.
    fn on(cap: u64, kept: u8) -> World {
        let mut w = World::new();
        w.layer.set_levels_kept(kept);
        w.layer.set_shared_levels(Some(cap));
        w
    }

    /// Begins a frame at `norm` and requests `asks` under fresh keys, one
    /// placed miss each.
    fn build(&mut self, norm: f64, asks: &[(u64, Via)]) -> (Out, Vec<Want>) {
        let level = self.layer.begin_frame(norm);
        let mut out = Out {
            level,
            refs: Vec::new(),
            figs: Vec::new(),
            makes: 0,
            flats: CommittedFlats::default(),
            fills: Vec::new(),
        };
        let mut wants = Vec::new();
        for &(id, via) in asks {
            self.key += 1;
            let want = self
                .layer
                .request_with(self.key, |_, flats| {
                    let (r, fig) = ask(flats, id, via, &mut out.makes)?;
                    out.refs.push(r);
                    out.figs.push(fig);
                    let c = placed_at(&fig, norm, flats.level());
                    Ok::<_, Error>((Make::PlacedChecked(r, c), ()))
                })
                .expect("the request succeeds");
            wants.push(want);
        }
        (out, wants)
    }

    /// [`World::build`], committed, and its render issued.
    fn frame(&mut self, norm: f64, asks: &[(u64, Via)]) -> Out {
        let (mut out, wants) = self.build(norm, asks);
        let (rasters, flats) = self.layer.commit_flat(&mut self.r).expect("commits");
        out.flats = flats;
        out.fills = wants
            .iter()
            .map(|&w| self.r.rasters[&rasters[w].0].clone())
            .collect();
        self.issue();
        out
    }

    /// The render of the frame just committed is issued.
    fn issue(&mut self) {
        self.r.issued += 1;
        self.layer.issued(TimelineValue::new(self.r.issued));
    }

    /// Completes every render issued, releases every retiree, and checks
    /// the layer's counts against what the stub then holds: the flats
    /// released, in order.
    fn settle(&mut self, what: &str) -> Vec<FlatId> {
        let before = self.r.releases().len();
        self.r.completed = self.r.issued;
        self.layer.release_due_flat(&mut self.r).expect("releases");
        self.counts_match(what);
        self.r.releases().split_off(before)
    }

    /// The counts, when the layer has no retiree: every flat the stub
    /// holds is held, and those at S are shared.
    fn counts_match(&self, what: &str) {
        let shared = self.r.shared_ids();
        assert_eq!(self.layer.flats_shared(), shared.len(), "{what}: shared");
        assert_eq!(self.layer.flats_held(), self.r.flats.len(), "{what}: held");
        assert_eq!(
            self.layer.flat_bytes_held(&self.r),
            Ok(self.r.sum(&self.r.ids())),
            "{what}: bytes"
        );
    }
}

/// `asks` of `ids` through one entry.
fn via(via: Via, ids: &[u64]) -> Vec<(u64, Via)> {
    ids.iter().map(|&id| (id, via)).collect()
}

fn shared(ids: &[u64]) -> Vec<(u64, Via)> {
    via(Via::Shared, ids)
}

/// The handles of refs that are all `Held`.
fn held(refs: &[FlatRef]) -> Vec<FlatId> {
    refs.iter()
        .map(|r| match r {
            FlatRef::Held(id) => *id,
            FlatRef::Pending(i) => panic!("Pending({i}), want a held flat"),
        })
        .collect()
}

fn flat_ids(ids: &[u32]) -> Vec<FlatId> {
    ids.iter().map(|&i| FlatId(i)).collect()
}

fn id_set(ids: &[u32]) -> BTreeSet<FlatId> {
    ids.iter().map(|&i| FlatId(i)).collect()
}

/// Whether `f` panics.
fn panics(f: impl FnOnce()) -> bool {
    catch_unwind(AssertUnwindSafe(f)).is_err()
}

const NO_CAP: u64 = u64::MAX;

// ---------------------------------------------------------------------
// The request.

/// Path 7 twice in a frame at level 2 is one upload and one call of
/// `make`; frames at levels 4 and 16 find it held, with the same handle,
/// figures at S and no call; each frame's rasters are those of a layer
/// that flattens at the frame's level, whose uploads are three. Seen at
/// levels kept 1 and 2.
///
/// Catches: the map keyed by the level; a hit calling `make`; the
/// frame's uploads not searched; shared flats retired with a level.
#[test]
#[ignore = "sl0"]
fn one_upload_serves_three_levels() {
    for kept in [1, 2] {
        let mut w = World::on(NO_CAP, kept);
        let mut today = World::new();
        today.layer.set_levels_kept(kept);
        let mut uploads = (0, 0);
        for (i, (norm, level)) in [(1.5, 2.0), (3.0, 4.0), (12.0, 16.0)]
            .into_iter()
            .enumerate()
        {
            let out = w.frame(norm, &shared(&[7, 7]));
            assert_eq!(out.level, level);
            let first = usize::from(i == 0);
            assert_eq!((out.makes, out.flats.uploaded), (first, first), "{norm}");
            if i == 0 {
                assert_eq!(out.refs, [FlatRef::Pending(0); 2]);
            } else {
                assert_eq!(out.refs, [FlatRef::Held(FlatId(0)); 2], "{norm}");
            }
            let want = *checked(7, SHARED_LEVEL).expect("flattens").figures();
            assert_eq!(out.figs, [want; 2], "{norm}: the figures at S");
            let there = today.frame(norm, &via(Via::Checked, &[7, 7]));
            assert_eq!(out.fills, there.fills, "{norm}: the rasters");
            assert_eq!(out.flats.placed, there.flats.placed);
            assert_eq!(out.flats.placed_segments, there.flats.placed_segments);
            uploads.0 += out.flats.uploaded;
            uploads.1 += there.flats.uploaded;
            assert_eq!(w.settle("a level"), [], "{norm}: no flat retired");
        }
        assert_eq!(uploads, (1, 3));
    }
}

/// A witness at the frame's level, one bit under S, or at S's half is
/// `Error::InvalidFlatPath`, for a path without curves (flattened there)
/// and for a curved one, and nothing is held: the closure can ask again
/// at S and gets upload 0, and the commit uploads only that.
///
/// Catches: the check left out; the check against the frame's level; the
/// upload pushed before the check.
#[test]
#[ignore = "sl0"]
fn witness_not_at_s_is_refused() {
    for (id, level) in [
        (7, 2.0),
        (7, down(SHARED_LEVEL)),
        (7, p2(1023)),
        (CURVED, 2.0),
    ] {
        let mut w = World::on(NO_CAP, 1);
        w.layer.begin_frame(1.5);
        let mut makes = 0;
        w.layer
            .request_with(1, |_, flats| {
                let got = flats.request_flat_shared(id, || checked(id, level));
                assert_eq!(got, Err(Error::InvalidFlatPath), "{level:e}");
                let (r, fig) = ask(flats, 7, Via::Shared, &mut makes)?;
                assert_eq!((r, makes), (FlatRef::Pending(0), 1), "{level:e}");
                let c = placed_at(&fig, 1.5, flats.level());
                Ok::<_, Error>((Make::PlacedChecked(r, c), ()))
            })
            .expect("the request succeeds");
        let (_, flats) = w.layer.commit_flat(&mut w.r).expect("commits");
        assert_eq!(flats.uploaded, 1, "{level:e}");
        w.issue();
        w.settle("after a refusal");
        assert_eq!(w.layer.flats_shared(), 1);
    }
}

/// One path through both kinds of entry in one frame, while its upload is
/// pending, panics, whichever comes first and whichever of today's
/// entries it is, in one closure or in two; the second closure is not
/// called. Two paths, one each way, do not.
///
/// Catches: a pending upload found by path alone (the second entry would
/// place a flat at S as one at the level, or a flat that leaves with its
/// level as a shared one); the check in one direction only, or in
/// `request_flat_checked` but not in `request_flat`.
#[test]
#[ignore = "sl0"]
fn two_entries_in_one_frame() {
    for other in [Via::Checked, Via::Plain] {
        for (first, second) in [(Via::Shared, other), (other, Via::Shared)] {
            for one_closure in [true, false] {
                let what = format!("{first:?} then {second:?}, one closure: {one_closure}");
                let mut w = World::on(NO_CAP, 1);
                let mut makes = 0;
                if one_closure {
                    w.layer.begin_frame(1.5);
                    let _ = w.layer.request_with(1, |_, flats| {
                        ask(flats, 7, first, &mut makes)?;
                        let twice = panics(|| {
                            let _ = ask(flats, 7, second, &mut makes);
                        });
                        assert!(twice, "{what}: no panic");
                        Err::<(Make, ()), _>(Error::InvalidFlatPath)
                    });
                    assert_eq!(makes, 1, "{what}: the second closure");
                } else {
                    w.build(1.5, &[(7, first)]);
                    assert!(
                        panics(|| {
                            w.build(1.5, &[(7, second)]);
                        }),
                        "{what}: no panic"
                    );
                }
                let mut w = World::on(NO_CAP, 1);
                let out = w.frame(1.5, &[(7, first), (8, second), (7, first)]);
                assert_eq!(out.flats.uploaded, 2, "{what}: two paths");
                w.settle("two paths");
            }
        }
    }
}

/// The panic is for a pending upload only. Path 7 held as shared and
/// asked for at the level, or held at the level and asked for as shared,
/// is uploaded once more for the other entry; from then on both entries
/// find it held, each its own flat, in either order in one frame.
///
/// Also a frame where the path is held through one entry and pending
/// through the other: the first entry still hits its held flat.
///
/// Catches: a shared request that searches the level's map (or the
/// reverse); the panic made for held flats; the uploads searched before
/// the held map.
#[test]
#[ignore = "sl0"]
fn held_both_ways_is_no_conflict() {
    for (first, second) in [(Via::Shared, Via::Checked), (Via::Checked, Via::Shared)] {
        let mut w = World::on(NO_CAP, 1);
        w.frame(1.5, &[(7, first)]);
        let out = w.frame(1.5, &[(7, second), (7, first), (7, second)]);
        assert_eq!(
            out.refs,
            [
                FlatRef::Pending(0),
                FlatRef::Held(FlatId(0)),
                FlatRef::Pending(0)
            ],
            "{second:?} after {first:?}"
        );
        assert_eq!((out.makes, out.flats.uploaded), (1, 1));
        let level = |v: Via| if v == Via::Shared { SHARED_LEVEL } else { 2.0 };
        let levels: Vec<f64> = out.figs.iter().map(|f| f.level).collect();
        assert_eq!(levels, [level(second), level(first), level(second)]);
        assert_eq!(out.fills[0], out.fills[1], "one raster by both");
        let out = w.frame(1.5, &[(7, first), (7, second)]);
        assert_eq!(held(&out.refs), flat_ids(&[0, 1]));
        assert_eq!(w.settle("both ways"), []);
        assert_eq!((w.layer.flats_shared(), w.layer.flats_held()), (1, 2));
        // The level's flat leaves with its level, the shared one stays.
        let out = w.frame(3.0, &[(7, Via::Shared)]);
        let id = held(&out.refs)[0];
        assert_eq!(id, FlatId(u32::from(first != Via::Shared)));
        assert_eq!(w.settle("the level left"), [FlatId(1 - id.0)]);
    }
}

/// With the setting off (by default, set off, or set on then off) the
/// entry panics before calling its closure, whether or not the path is
/// held at the level or pending.
///
/// Catches: the entry falling back to today's path when off.
#[test]
#[ignore = "sl0"]
fn panics_with_the_setting_off() {
    type Set = fn(&mut L);
    let ways: [(&str, Set); 3] = [
        ("default", |_| {}),
        ("None", |l| l.set_shared_levels(None)),
        ("on then off", |l| {
            l.set_shared_levels(Some(NO_CAP));
            l.set_shared_levels(None);
        }),
    ];
    for (what, set) in ways {
        let none: &[(u64, Via)] = &[];
        for before in [none, &[(7, Via::Checked)]] {
            let mut w = World::new();
            set(&mut w.layer);
            w.frame(1.5, before);
            w.layer.begin_frame(1.5);
            let mut makes = 0;
            let _ = w.layer.request_with(9, |_, flats| {
                assert!(
                    panics(|| {
                        let _ = ask(flats, 7, Via::Shared, &mut makes);
                    }),
                    "{what}: no panic"
                );
                Err::<(Make, ()), _>(Error::InvalidFlatPath)
            });
            assert_eq!(makes, 0, "{what}");
        }
    }
}

/// READING: as its two siblings, the entry panics in a frame without
/// `begin_frame` (such a frame's uploads would be held by nothing).
#[test]
#[ignore = "sl0"]
fn panics_without_begin_frame() {
    let mut w = World::on(NO_CAP, 1);
    // Held, so that only the missing level can be the reason.
    w.frame(1.5, &shared(&[7]));
    let mut asked = false;
    let _ = w.layer.request_with(9, |_, flats| {
        asked = true;
        assert!(panics(|| {
            let _ = ask(flats, 7, Via::Shared, &mut 0);
        }));
        Err::<(Make, ()), _>(Error::InvalidFlatPath)
    });
    assert!(asked);
}

/// G2's refusal is the caller's. At frame level 2 a held and a pending
/// shared flat are given for any norm, `Flats::level` is still 2, and
/// placing the figures given succeeds at a norm of 2 and just above:
/// nothing but the caller's check stands between that norm and a raster
/// R19b does not allow. The caller's check at `Flats::level` refuses
/// exactly what a flat at the level refuses; the fill is then prepared,
/// and the flat asked for is held all the same.
///
/// Catches: `Flats::level` giving S after a shared request; figures
/// given with the frame's level in place of S (the caller could not tell
/// what it holds, and `commit_flat`'s witness would be of another flat);
/// the layer refusing.
#[test]
#[ignore = "sl0"]
fn refusal_is_the_callers() {
    let mut w = World::on(NO_CAP, 1);
    w.frame(1.5, &shared(&[7]));
    let level = w.layer.begin_frame(1.5);
    assert_eq!(level, 2.0);
    let mut key = 100;
    for id in [7, 8] {
        for (norm, fits) in [(2.0, true), (up(2.0), false), (3.0, false)] {
            let m = Transform::new(norm, 0.0, 0.0, 0.0);
            key += 1;
            w.layer
                .request_with(key, |_, flats| {
                    let (r, fig) = ask(flats, id, Via::Shared, &mut 0)?;
                    assert_eq!(flats.level(), 2.0, "the frame's level");
                    assert_eq!(fig.level.to_bits(), SHARED_LEVEL.to_bits());
                    assert!(place_figures(&fig, m, T).is_ok(), "norm {norm}");
                    let own = checked(id, 2.0)?;
                    let today = place_figures(own.figures(), m, T);
                    let got = place_for_level(&fig, m, T, flats.level());
                    assert_eq!(got, today, "norm {norm}");
                    assert_eq!(got.is_ok(), fits, "norm {norm}");
                    Ok::<_, Error>(match got {
                        Ok(p) => (Make::Placed(r, p), ()),
                        Err(_) => (Make::Prepared(prepared(id, m)), ()),
                    })
                })
                .expect("the request succeeds");
        }
    }
    let (rasters, flats) = w.layer.commit_flat(&mut w.r).expect("commits");
    assert_eq!((rasters.prepared, flats.placed, flats.uploaded), (4, 2, 1));
    w.issue();
    w.settle("after refusals");
    assert_eq!(w.layer.flats_shared(), 2);
}

/// Path `id` prepared by R19 under `m`.
fn prepared(id: u64, m: Transform) -> PreparedFill {
    prepare(&Fill {
        path: path_of(id),
        rule: FillRule::NonZero,
        transform: m,
    })
    .expect("prepares")
}

/// A closure that asks for two flats and places the first, whose n is
/// then not at hand: `placed_segments` is the first's n, for both shared
/// (n of 5 and 14) held over a level change at levels kept 1 and 2, both
/// pending, and one of each kind either way round; and the raster is the
/// first's.
///
/// Catches: the counts of shared flats dropped with a level's
/// (a panic) or never kept; a held ref looked up in one map only; the
/// last given n taken for any ref.
#[test]
#[ignore = "sl0"]
fn first_of_two_shared_paths_is_placed() {
    // n = 3 + id mod 17, and 3 more when id mod 3 is 1.
    let (a, b) = (2, 11);
    let n = |id: u64| checked(id, 64.0).expect("flattens").figures().segments as usize;
    assert_eq!((n(a), n(b)), (5, 14));
    let c = CURVED;
    for kept in [1, 2] {
        let mut w = World::on(NO_CAP, kept);
        let mut key = 0;
        // Pending at norm 1.5; held at 1.6; held over a level change at
        // 3.0; and after a swap or a second change at 0.9.
        for norm in [1.5, 1.6, 3.0, 0.9] {
            for (first, second) in [(a, b), (b, a), (a, c), (c, a)] {
                let level = w.layer.begin_frame(norm);
                key += 1;
                let entry = |id: u64| if id == c { Via::Checked } else { Via::Shared };
                let mut want_n = 0;
                let want = w
                    .layer
                    .request_with(key, |_, flats| {
                        let (r, fig) = ask(flats, first, entry(first), &mut 0)?;
                        ask(flats, second, entry(second), &mut 0)?;
                        want_n = fig.segments as usize;
                        let p = placed_at(&fig, norm, level);
                        Ok::<_, Error>((Make::PlacedChecked(r, p), ()))
                    })
                    .expect("the request succeeds");
                let (rasters, flats) = w.layer.commit_flat(&mut w.r).expect("commits");
                let what = format!("kept {kept}, norm {norm}, {first} of {first}, {second}");
                assert_eq!(flats.placed_segments, want_n, "{what}");
                let fill = &w.r.rasters[&rasters[want].0];
                assert_eq!(fill.segments.len(), want_n, "{what}: the raster");
                w.issue();
                w.settle(&what);
            }
        }
        assert_eq!(w.layer.flats_shared(), 2);
    }
}

// ---------------------------------------------------------------------
// What is held.

/// Shared paths 1, 2 and curved C, C + 1 over the levels 2, 4, 16 and
/// back to 4: at levels kept 1 each change retires the two curved flats
/// alone; at 2 the third level retires level 2's two and the return is a
/// swap that retires none. The shared flats stay, with their handles,
/// their counts and their bytes, and are uploaded once.
///
/// Catches: shared flats in a level's map or sum; a level change zeroing
/// the shared sum, or a swap moving it; `flats_held` or
/// `flat_bytes_held` leaving them out, or counting them twice.
#[test]
#[ignore = "sl0"]
fn level_change_leaves_shared_flats() {
    let c = CURVED;
    let asks = [
        (1, Via::Shared),
        (c, Via::Checked),
        (2, Via::Shared),
        (c + 1, Via::Checked),
    ];
    for (kept, want) in [
        (1, [(4, 0, 4), (2, 2, 4), (2, 2, 4), (2, 2, 4)]),
        (2, [(4, 0, 4), (2, 0, 6), (2, 2, 6), (0, 0, 6)]),
    ] {
        let mut w = World::on(NO_CAP, kept);
        for ((norm, level), (uploaded, released, held_now)) in
            [(1.5, 2.0), (3.0, 4.0), (12.0, 16.0), (3.0, 4.0)]
                .into_iter()
                .zip(want)
        {
            let what = format!("kept {kept}, level {level}");
            let out = w.frame(norm, &asks);
            assert_eq!(out.level, level, "{what}");
            assert_eq!(out.flats.uploaded, uploaded, "{what}");
            if norm != 1.5 {
                let of = [out.refs[0], out.refs[2]];
                assert_eq!(held(&of), flat_ids(&[0, 2]), "{what}");
            }
            // Before the retirees are released too: they are not counted.
            assert_eq!(w.layer.flats_held(), held_now, "{what}");
            assert_eq!(w.layer.flats_shared(), 2, "{what}");
            let gone = w.settle(&what);
            assert_eq!(gone.len(), released, "{what}");
            assert_eq!(w.r.shared_ids(), id_set(&[0, 2]), "{what}");
        }
    }
}

/// A scene with no curve: the level maps are empty throughout, yet the
/// level is current, kept and swapped as ever, nothing is retired and
/// each path is uploaded once.
///
/// Catches: a level change taken from the level's map being empty or not.
#[test]
#[ignore = "sl0"]
fn scene_of_lines_only() {
    for kept in [1, 2] {
        let mut w = World::on(NO_CAP, kept);
        let mut uploaded = 0;
        for (norm, level) in [
            (1.5, 2.0),
            (3.0, 4.0),
            (0.9, [1.0, 2.0][usize::from(kept) - 1]),
        ] {
            let out = w.frame(norm, &shared(&[1, 2, 3]));
            uploaded += out.flats.uploaded;
            assert_eq!(out.level, level, "kept {kept}");
            assert_eq!(w.layer.level(), Some(level), "kept {kept}");
            assert_eq!(w.settle("lines only"), [], "kept {kept}: {norm}");
        }
        assert_eq!((uploaded, w.layer.flats_shared()), (3, 3));
        // `set_levels_kept(1)` retires the kept level, not shared flats.
        w.layer.set_levels_kept(1);
        assert_eq!(w.settle("kept 1"), []);
    }
}

/// Current level 16 (path C), kept 4 (C + 1), shared 5 then 3, and the
/// retirees C + 2 of level 2 (its tag not complete): `take_all_flats`
/// gives the current level's, the kept level's, the shared ones in their
/// map's order (3 before 5), then the retirees; after it nothing is held
/// or counted, every handle is released once, the setting stands and the
/// shared paths are uploaded again.
///
/// Catches: the shared flats left out (a leak), or after the retirees;
/// the sum or a count kept; the setting reset.
#[test]
#[ignore = "sl0"]
fn take_all_flats_order() {
    let c = CURVED;
    let mut w = World::on(NO_CAP, 2);
    w.frame(1.5, &[(c + 2, Via::Checked), (5, Via::Shared)]);
    w.frame(3.0, &[(c + 1, Via::Checked), (3, Via::Shared)]);
    w.frame(12.0, &[(c, Via::Checked)]);
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (4, 2));
    let all = w.layer.take_all_flats();
    assert_eq!(all, flat_ids(&[4, 2, 3, 1, 0]));
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (0, 0));
    assert_eq!(w.layer.flat_bytes_held(&w.r), Ok(0));
    assert_eq!(w.layer.level(), None);
    assert_eq!(w.layer.shared_levels(), Some(NO_CAP), "the setting stays");
    w.r.completed = w.r.issued;
    for id in all {
        w.r.release_flat(id).expect("held by the stub");
    }
    assert!(w.r.flats.is_empty());
    assert!(w.layer.take_all_flats().is_empty());
    let out = w.frame(3.0, &shared(&[5, 3]));
    assert_eq!(out.refs, [FlatRef::Pending(0), FlatRef::Pending(1)]);
    w.settle("after take_all_flats");
}

/// `forget_all` after its renderer was dropped: no shared flat is held,
/// counted or retired, the setting stands, and a new renderer whose ids
/// start at 0 again gets every path again; the counts of the old handles
/// do not come back (n of the new flat 0 is its own).
///
/// Catches: `forget_all` keeping the shared map, its counts or its sum.
#[test]
#[ignore = "sl0"]
fn forget_all_forgets_shared_flats() {
    let mut w = World::on(NO_CAP, 1);
    w.frame(1.5, &shared(&[1, 2]));
    w.layer.forget_all();
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (0, 0));
    assert_eq!(w.layer.flat_bytes_held(&w.r), Ok(0));
    assert_eq!(w.layer.shared_levels(), Some(NO_CAP), "the setting stays");
    assert!(w.layer.take_all_flats().is_empty());
    w.r = Stub {
        issued: w.r.issued,
        ..Stub::default()
    };
    let out = w.frame(3.0, &shared(&[2, 1]));
    assert_eq!((out.makes, out.flats.uploaded), (2, 2));
    w.settle("after forget_all");
}

/// A frame to a new level, over the cap, that asks for a held shared
/// path (1), a new one (3) and a curved one, fails at each upload, at
/// `rasterize_all` and at the placed batch: the renderer holds what it
/// held, the layer's counts, bytes and level are as before, nothing is
/// retired, by the cap least of all. The same frame then succeeds,
/// uploads both again, and the cap acts. Over a change to a new level and
/// a swap.
///
/// Catches: the shared map, its sum or the cap's retirement written
/// before the calls succeed; an unwinding that releases a held shared
/// flat, or leaves out an uploaded one.
#[test]
#[ignore = "sl0"]
fn failed_commits_change_nothing() {
    let c = CURVED;
    for swap in [false, true] {
        for point in 0..4 {
            let what = format!("swap {swap}, failing point {point}");
            let mut w = World::on(NO_CAP, 2);
            if swap {
                w.frame(1.5, &[(c + 1, Via::Checked)]);
                w.settle(&what);
            }
            w.frame(3.0, &shared(&[1, 2]));
            w.settle(&what);
            w.layer.set_shared_levels(Some(0));
            let before = (
                w.r.ids(),
                w.layer.flats_held(),
                w.layer.flats_shared(),
                w.layer.flat_bytes_held(&w.r),
                w.layer.level(),
            );
            let norm = if swap { 0.9 } else { 12.0 };
            let asks = [
                (1, Via::Shared),
                (3, Via::Shared),
                (c, Via::Checked),
                (1, Via::Shared),
            ];
            let releases = w.r.releases().len();
            w.build(norm, &asks);
            match point {
                0 | 1 => w.r.fail_upload_in = Some(point),
                2 => w.r.fail_rasterize_all = true,
                _ => w.r.fail_placed = true,
            }
            assert!(w.layer.commit_flat(&mut w.r).is_err(), "{what}");
            w.r.no_failure();
            // The unwinding released the uploads of this frame only.
            let uploaded = [0, 1, 2, 2][point];
            assert_eq!(w.r.releases().len(), releases + uploaded, "{what}");
            let after = (
                w.r.ids(),
                w.layer.flats_held(),
                w.layer.flats_shared(),
                w.layer.flat_bytes_held(&w.r),
                w.layer.level(),
            );
            assert_eq!(after, before, "{what}");
            assert_eq!(w.settle(&what), [], "{what}: nothing was retired");
            let out = w.frame(norm, &asks);
            assert_eq!(out.level, if swap { 2.0 } else { 16.0 }, "{what}");
            assert_eq!(out.flats.uploaded, 2, "{what}: 3 and the curved one");
            w.settle(&what);
            assert_eq!(w.layer.flats_shared(), 2, "{what}: 1 and 3");
        }
    }
}

/// An abandoned frame's shared uploads are dropped, whether by `abandon`
/// or by a closure's error; the next frame calls `make` again for upload
/// 0, and may ask through the other entry.
#[test]
#[ignore = "sl0"]
fn abandon_drops_pending_shared_uploads() {
    let mut w = World::on(NO_CAP, 1);
    w.build(1.5, &shared(&[1, 2]));
    w.layer.abandon();
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (0, 0));
    w.build(1.5, &shared(&[1]));
    let failed = w.layer.request_with(99, |_, flats| {
        flats.request_flat_shared(2, || Err(Error::ExtentOutOfRange))?;
        Ok::<_, Error>((Make::Prepared(prepared(2, Transform::IDENTITY)), ()))
    });
    assert_eq!(failed, Err(Error::ExtentOutOfRange), "make's own error");
    let out = w.frame(1.5, &[(2, Via::Shared), (1, Via::Checked)]);
    assert_eq!(out.refs, [FlatRef::Pending(0), FlatRef::Pending(1)]);
    assert_eq!((out.makes, out.flats.uploaded), (2, 2));
    w.settle("after two abandoned frames");
    assert_eq!(w.layer.flats_shared(), 1);
}

// ---------------------------------------------------------------------
// The setting.

/// Off by default; `Some(cap)` and `None` read back; the setting stays
/// over `take_all_flats`, `forget_all`, `abandon` and `set_levels_kept`,
/// and does not change levels kept. Changing the cap retires nothing by
/// itself.
#[test]
#[ignore = "sl0"]
fn setting_reads_back_and_survives() {
    let mut layer = L::new();
    assert_eq!(layer.shared_levels(), None, "off by default");
    assert_eq!(layer.flats_shared(), 0);
    for cap in [Some(0), Some(16_000_000), None, Some(u64::MAX)] {
        layer.set_shared_levels(cap);
        assert_eq!(layer.shared_levels(), cap);
    }
    layer.take_all_flats();
    layer.forget_all();
    layer.begin_frame(1.0);
    layer.abandon();
    layer.set_levels_kept(2);
    assert_eq!(layer.shared_levels(), Some(u64::MAX));
    layer.set_shared_levels(None);
    assert_eq!(layer.levels_kept(), 2);

    let mut w = World::on(NO_CAP, 1);
    w.frame(1.5, &shared(&[1, 2]));
    w.layer.set_shared_levels(Some(0));
    assert_eq!(w.layer.flats_shared(), 2, "a lower cap waits for a commit");
    assert_eq!(w.settle("a lower cap"), []);
}

/// READING: "between frames" is `set_levels_kept`'s: a call after
/// `begin_frame` panics, before its commit or `abandon`.
#[test]
#[ignore = "sl0"]
fn set_shared_levels_panics_inside_a_frame() {
    for cap in [None, Some(0), Some(NO_CAP)] {
        let mut layer = L::new();
        // Between frames it does not.
        layer.set_shared_levels(cap);
        layer.begin_frame(3.0);
        assert!(panics(|| layer.set_shared_levels(cap)), "{cap:?}");
    }
}

/// Going on with paths 1 and 2 held at the level leaves them there: a
/// shared request of 1 uploads it a second time, held twice until the
/// level goes, which retires the level's two and leaves the shared one.
///
/// Catches: going on moving or retiring the level's flats.
#[test]
#[ignore = "sl0"]
fn going_on_leaves_the_levels_flats() {
    let mut w = World::new();
    w.frame(1.5, &via(Via::Checked, &[1, 2]));
    w.layer.set_shared_levels(Some(NO_CAP));
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (2, 0));
    let out = w.frame(1.5, &shared(&[1]));
    assert_eq!((out.refs[0], out.makes), (FlatRef::Pending(0), 1));
    assert_eq!(w.settle("held twice"), []);
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (3, 1));
    let out = w.frame(3.0, &shared(&[1]));
    assert_eq!(held(&out.refs), [FlatId(2)]);
    assert_eq!(w.settle("the level left"), flat_ids(&[0, 1]));
}

/// Going off with shared 1, 2 and a curved flat held, frame 2 still
/// running: the shared two are counted no more at once, released only
/// when the last issued value completes, once each; the curved flat, the
/// level and the rasters stay. On again: 1 is a miss, uploaded anew.
/// Setting `None` twice, or with none held, retires nothing.
///
/// Catches: going off dropping the map without retiring (a leak), or
/// releasing at once, or with an older tag; the sum kept; the level's
/// flats retired too; going on finding a retired flat.
#[test]
#[ignore = "sl0"]
fn going_off_retires_every_shared_flat() {
    let mut w = World::on(NO_CAP, 1);
    let asks = [(1, Via::Shared), (CURVED, Via::Checked), (2, Via::Shared)];
    w.frame(1.5, &asks);
    w.frame(1.5, &asks);
    w.r.completed = 1;
    let rasters = w.layer.len();
    w.layer.set_shared_levels(None);
    assert_eq!(w.layer.shared_levels(), None);
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (1, 0));
    assert_eq!(w.layer.flat_bytes_held(&w.r), Ok(w.r.bytes[&FlatId(1)]));
    assert_eq!((w.layer.level(), w.layer.len()), (Some(2.0), rasters));
    w.layer.release_due_flat(&mut w.r).expect("releases");
    assert_eq!(w.r.releases(), [], "frame 2 can still use both");
    w.layer.set_shared_levels(None);
    // On again before they are released: they do not come back.
    w.layer.set_shared_levels(Some(NO_CAP));
    let out = w.frame(1.5, &asks);
    assert_eq!(
        out.refs,
        [
            FlatRef::Pending(0),
            FlatRef::Held(FlatId(1)),
            FlatRef::Pending(1)
        ]
    );
    let mut gone = w.settle("on again");
    gone.sort();
    assert_eq!(gone, flat_ids(&[0, 2]));
    w.layer.set_shared_levels(None);
    assert_eq!(w.settle("off").len(), 2);
    w.layer.set_shared_levels(None);
    assert_eq!(w.settle("off twice"), []);
}

/// The frames of the two tests below: (norm, paths) over a pan, a level
/// change, a return and a third level.
const FRAMES: [(f64, [u64; 3]); 5] = [
    (1.5, [1, 2, CURVED]),
    (1.6, [1, 2, 3]),
    (3.0, [2, 3, CURVED]),
    (1.6, [1, 2, CURVED]),
    (12.0, [1, 1, 2]),
];

/// The renderer's calls over [`FRAMES`] on a layer whose setting `set`
/// makes, each frame's retirees released when it completes; and the
/// layer's counts after each.
fn calls_of(kept: u8, set: impl Fn(&mut L)) -> (Vec<Call>, Vec<(usize, u64)>) {
    let mut w = World::new();
    w.layer.set_levels_kept(kept);
    set(&mut w.layer);
    let mut counts = Vec::new();
    for (norm, ids) in FRAMES {
        w.frame(norm, &via(Via::Checked, &ids));
        w.r.completed = w.r.issued;
        w.layer.release_due_flat(&mut w.r).expect("releases");
        let bytes = w.layer.flat_bytes_held(&w.r).expect("the sum");
        counts.push((w.layer.flats_held(), bytes));
    }
    (w.r.log.take(), counts)
}

/// Every call a layer that knows no setting makes over [`FRAMES`], by
/// hand, at levels kept 1: the uploads, the two batches, one `flat_bytes`
/// per upload, then the releases of the level left, in its map's order.
/// Not ignored: it is what the layer does today, and what it must do
/// with the setting off after sl0.
///
/// Catches: any renderer call added to the off path; a level change
/// that releases one by one in another order.
#[test]
fn default_layer_is_today() {
    let (u, all, f) = (Call::Upload, Call::RasterizeAll(0), Call::FlatBytes);
    let id = FlatId;
    let gone = |i| Call::ReleaseFlat(FlatId(i));
    let placed = |ids: &[u32]| Call::Placed(flat_ids(ids));
    let want = [
        // Level 2: 1, 2, C.
        vec![u(2.0), u(2.0), u(2.0), all.clone(), placed(&[0, 1, 2])],
        vec![f(id(0)), f(id(1)), f(id(2))],
        // Level 2: 3 is new.
        vec![u(2.0), all.clone(), placed(&[0, 1, 3]), f(id(3))],
        // Level 4: 2, 3, C; level 2's 1, 2, 3, C go.
        vec![u(4.0), u(4.0), u(4.0), all.clone(), placed(&[4, 5, 6])],
        vec![f(id(4)), f(id(5)), f(id(6))],
        vec![gone(0), gone(1), gone(3), gone(2)],
        // 1.6 fits level 4: 1 is new.
        vec![u(4.0), all.clone(), placed(&[7, 4, 6]), f(id(7))],
        // Level 16: 1 once, 2; level 4's 1, 2, 3, C go.
        vec![
            u(16.0),
            u(16.0),
            all,
            placed(&[8, 8, 9]),
            f(id(8)),
            f(id(9)),
        ],
        vec![gone(7), gone(4), gone(5), gone(6)],
    ]
    .concat();
    let (log, counts) = calls_of(1, |_| {});
    assert_eq!(log, want);
    let held: Vec<usize> = counts.iter().map(|c| c.0).collect();
    assert_eq!(held, [3, 4, 3, 4, 2]);
}

/// The same calls and counts, at levels kept 1 and 2, on a layer set to
/// `None`, on one set on and then off, and (its `flat_bytes` calls aside)
/// on one that is on with a cap of 0 and is never asked for a shared
/// path: nothing is counted, held or removed that is not today.
///
/// Not seen here: the time of the level change with the setting off,
/// which must stay one `clear` of the counts (the review's P1); the
/// builder shows it by the diff.
///
/// Catches: the off path sharing, or thinning a level's flats; the cap
/// compared with the sum of all flats.
#[test]
#[ignore = "sl0"]
fn off_is_today() {
    for kept in [1, 2] {
        let today = calls_of(kept, |_| {});
        let none = calls_of(kept, |l| l.set_shared_levels(None));
        assert_eq!(none, today, "kept {kept}: None");
        let on_off = calls_of(kept, |l| {
            l.set_shared_levels(Some(0));
            l.set_shared_levels(None);
        });
        assert_eq!(on_off, today, "kept {kept}: on then off");
        let quiet = |(log, counts): (Vec<Call>, Vec<(usize, u64)>)| {
            let log: Vec<Call> = log
                .into_iter()
                .filter(|c| !matches!(c, Call::FlatBytes(_)))
                .collect();
            (log, counts)
        };
        let unused = calls_of(kept, |l| l.set_shared_levels(Some(0)));
        assert_eq!(quiet(unused), quiet(today), "kept {kept}: on, unused");
    }
}

// ---------------------------------------------------------------------
// The cap.

/// Shared 0, 1, 2, 3 held at level 2; a frame at level 4 names 1 and the
/// new 4. The sum compared is the one after the commit: with a cap of
/// exactly all five flats' bytes none goes; with one byte less 0, 2 and 3
/// go and 1 and 4 stay.
///
/// (The design's must-pass, "never more than the cap or one level's
/// minting, whichever is more", needs this commit's uploads in the sum.)
///
/// Catches: `>=` for `>`; the sum before the uploads; the new flats
/// retired with the old; figures' bytes in place of the renderer's.
#[test]
#[ignore = "sl0"]
fn cap_counts_the_commits_uploads() {
    let all: u64 = (0..5).map(|i| shared_bytes_of(i, i as u32)).sum();
    for (cap, gone) in [(all, vec![]), (all - 1, flat_ids(&[0, 2, 3]))] {
        let mut w = World::on(cap, 1);
        w.frame(1.5, &shared(&[0, 1, 2, 3]));
        assert_eq!(w.settle("level 2"), []);
        let out = w.frame(3.0, &shared(&[1, 4]));
        assert_eq!(out.refs, [FlatRef::Held(FlatId(1)), FlatRef::Pending(0)]);
        assert_eq!(w.layer.flats_shared(), 5 - gone.len(), "cap {cap}");
        let mut got = w.settle("level 4");
        got.sort();
        assert_eq!(got, gone, "cap {cap}");
    }
}

/// With a cap of 0 and no level change nothing goes, however many paths
/// are asked for and dropped; the next level change keeps the one it
/// names. The retirees wait for the last issued value.
///
/// Catches: the cap at every commit, or at the request; the retirees
/// tagged with a value already complete.
#[test]
#[ignore = "sl0"]
fn cap_acts_only_at_a_level_change() {
    let mut w = World::on(0, 1);
    for ids in [[0, 1], [2, 3], [4, 5]] {
        w.frame(1.5, &shared(&ids));
        assert_eq!(w.settle("one level"), []);
    }
    assert_eq!(w.layer.flats_shared(), 6);
    // Frame 4 uses 0; frame 5 changes the level while 4 runs.
    w.frame(1.6, &shared(&[0]));
    w.frame(3.0, &shared(&[5]));
    assert_eq!(w.layer.flats_shared(), 1);
    assert_eq!(w.r.completed, 3);
    w.layer.release_due_flat(&mut w.r).expect("releases");
    assert_eq!(w.r.flats.len(), 6, "frame 4 can still use what it named");
    w.r.completed = 4;
    w.layer.release_due_flat(&mut w.r).expect("releases");
    assert_eq!(w.r.ids(), id_set(&[5]), "due at 4, the value issued last");
    w.settle("the one named");
}

/// Levels kept 2: at 2 then 4 with shared 0, 1 and one curved flat each;
/// the cap set to 0; a return to 2 is a swap, at which 0 goes and 1,
/// which it names, stays, with both levels' curved flats.
///
/// Catches: the cap at new levels only; the cap retiring a level's
/// flats.
#[test]
#[ignore = "sl0"]
fn cap_acts_at_a_swap() {
    let mut w = World::on(NO_CAP, 2);
    let asks = [(0, Via::Shared), (1, Via::Shared), (CURVED, Via::Checked)];
    w.frame(1.5, &asks);
    w.frame(3.0, &asks);
    w.settle("two levels");
    w.layer.set_shared_levels(Some(0));
    let out = w.frame(0.9, &asks[1..]);
    assert_eq!((out.level, out.flats.uploaded), (2.0, 0), "a swap");
    assert_eq!(w.settle("the swap"), [FlatId(0)]);
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (3, 1));
}

/// Over the cap, "named by a placed miss of that commit" is taken
/// literally. Shared 0 to 3 held; at a level change: 0 is behind a raster
/// that hits (its key does not carry the level), 1 is asked for and its
/// fill then prepared, 2 is asked for beside 3 and 3 is placed, 5 is new
/// and asked for beside 3, 6 is new and placed. 3 and 6 stay. Everything
/// given is released once, and 0's raster stays held without its flat.
///
/// Catches: a request taken for a name; the new uploads exempt; a placed
/// miss's own flat retired.
#[test]
#[ignore = "sl0"]
fn cap_keeps_what_placed_misses_name() {
    let mut w = World::on(NO_CAP, 1);
    w.frame(1.5, &shared(&[0, 1, 2, 3]));
    let key_of_0 = 1;
    w.settle("level 2");
    w.layer.set_shared_levels(Some(0));
    let level = w.layer.begin_frame(3.0);
    w.layer
        .request_with(key_of_0, |_, _| -> Result<(Make, ()), Error> {
            panic!("a hit")
        })
        .expect("hits");
    w.layer
        .request_with(100, |_, flats| {
            ask(flats, 1, Via::Shared, &mut 0)?;
            Ok::<_, Error>((Make::Prepared(prepared(1, transform(3.0))), ()))
        })
        .expect("the request succeeds");
    w.layer
        .request_with(101, |_, flats| {
            let (r, fig) = ask(flats, 3, Via::Shared, &mut 0)?;
            ask(flats, 2, Via::Shared, &mut 0)?;
            ask(flats, 5, Via::Shared, &mut 0)?;
            let c = placed_at(&fig, 3.0, level);
            Ok::<_, Error>((Make::PlacedChecked(r, c), ()))
        })
        .expect("the request succeeds");
    w.layer
        .request_with(102, |_, flats| {
            let (r, fig) = ask(flats, 6, Via::Shared, &mut 0)?;
            let c = placed_at(&fig, 3.0, level);
            Ok::<_, Error>((Make::PlacedChecked(r, c), ()))
        })
        .expect("the request succeeds");
    let (_, flats) = w.layer.commit_flat(&mut w.r).expect("commits");
    // 5 is flat 4 and 6 is flat 5.
    assert_eq!((flats.placed, flats.uploaded), (2, 2));
    assert_eq!(w.layer.flats_shared(), 2);
    w.issue();
    let mut gone = w.settle("level 4");
    gone.sort();
    assert_eq!(gone, flat_ids(&[0, 1, 2, 4]));
    assert_eq!(w.layer.len(), 4, "the raster of 0 among them");
    let out = w.frame(3.0, &shared(&[0, 3, 6]));
    assert_eq!(
        out.refs,
        [
            FlatRef::Pending(0),
            FlatRef::Held(FlatId(3)),
            FlatRef::Held(FlatId(5))
        ]
    );
    w.settle("after");
}

/// A level change by plain `commit` (prepared misses only) is a commit
/// that changes the level and names none: under the cap it leaves the
/// shared flats, over it all go. Without `begin_frame` it changes no
/// level, and none goes.
#[test]
#[ignore = "sl0"]
fn cap_at_a_plain_commit() {
    for (cap, norm, left) in [
        (NO_CAP, Some(3.0), 2),
        (0, None, 2),
        (0, Some(1.6), 2),
        (0, Some(3.0), 0),
    ] {
        let mut w = World::on(cap, 1);
        w.frame(1.5, &shared(&[1, 2]));
        w.settle("level 2");
        if let Some(norm) = norm {
            w.layer.begin_frame(norm);
        }
        w.layer
            .request(100, |_| {
                Ok::<_, Error>((prepared(1, Transform::IDENTITY), ()))
            })
            .expect("the request succeeds");
        w.layer.commit(&mut w.r).expect("commits");
        w.issue();
        assert_eq!(w.layer.flats_shared(), left, "cap {cap}, {norm:?}");
        w.settle("after a plain commit");
    }
}

/// What the cap retires leaves the sum: after a thinning to 1 and 2, a
/// cap of exactly their bytes lets a level change that names neither pass
/// (its own sum is no more), and one byte less does not. Counted over
/// again after a second round of uploads.
///
/// Catches: the sum not reduced, or reduced by the figures' bytes, or by
/// all that was held.
#[test]
#[ignore = "sl0"]
fn thinned_bytes_leave_the_sum() {
    for short in [0, 1] {
        let mut w = World::on(0, 1);
        w.frame(1.5, &shared(&[0, 1, 2, 3, 4]));
        w.frame(3.0, &shared(&[1, 2]));
        w.settle("thinned");
        let left = w.r.sum(&id_set(&[1, 2]));
        w.layer.set_shared_levels(Some(left - short));
        w.frame(12.0, &via(Via::Checked, &[CURVED]));
        w.settle("a level that names neither");
        let want = if short == 0 { 2 } else { 0 };
        assert_eq!(w.layer.flats_shared(), want, "{short} short");
        w.frame(12.0, &shared(&[5, 6]));
        w.settle("more uploads");
        assert_eq!(w.layer.flats_shared(), want + 2, "{short} short");
    }
}

/// s0's must-pass: a client that mints new paths without curves at each
/// of 300 level changes, with some of the last frame's, a few frames
/// within each level, and completions that lag. After every commit that
/// changes the level the shared bytes are at most the cap or what that
/// commit names, whichever is more, and when they exceed the cap they are
/// exactly what it names; within a level they grow by what is minted, as
/// today's. In the end every flat uploaded has been released once.
///
/// Catches: a cap that never acts, or acts on the count and not the
/// bytes; a sum that drifts; a thinned flat leaked or released early.
#[test]
#[ignore = "sl0"]
fn client_that_mints_paths() {
    // Levels 2, 4, 1 (2 at levels kept 2, a swap), 16, 2 (then too),
    // 64, 8, 1/2: each frame of the list changes the level.
    let norms = [1.5, 3.0, 0.9, 12.0, 1.5, 50.0, 6.0, 0.4];
    for kept in [1, 2] {
        for cap in [0, 300, 1_500, 20_000] {
            let what = format!("kept {kept}, cap {cap}");
            let mut rng = Rng(cap ^ u64::from(kept));
            let mut w = World::on(cap, kept);
            let (mut minted, mut last) = (0, Vec::new());
            let (mut thinned, mut under) = (0, 0);
            for i in 0..300 {
                let norm = norms[i % norms.len()];
                let mut held_before = 0;
                for within in 0..1 + rng.below(3) {
                    let old = w.layer.level();
                    let mut ids: Vec<u64> = last;
                    ids.truncate(rng.below(3) as usize);
                    for _ in 0..1 + rng.below(8) {
                        ids.push(minted);
                        minted += 1;
                    }
                    let shared_before = w.layer.flats_shared();
                    let out = w.frame(norm, &shared(&ids));
                    let changed = old != Some(out.level);
                    assert_eq!(changed, within == 0, "{what}: {norm}");
                    let bytes = w.layer.flat_bytes_held(&w.r).expect("the sum");
                    // Every flat here is shared; those named now are in
                    // use by the frame just issued.
                    let named: BTreeSet<FlatId> =
                        w.r.used
                            .iter()
                            .filter(|&(_, &v)| v == w.r.issued)
                            .map(|(&id, _)| id)
                            .collect();
                    assert_eq!(named.len(), ids.len(), "{what}");
                    let named = w.r.sum(&named);
                    if changed {
                        assert!(bytes <= cap.max(named), "{what}: {bytes} held");
                        if bytes > cap {
                            assert_eq!(bytes, named, "{what}: over the cap");
                        }
                        if w.layer.flats_shared() < shared_before + out.flats.uploaded {
                            thinned += 1;
                        } else {
                            under += 1;
                        }
                    } else {
                        assert!(bytes <= held_before + named, "{what}: {bytes} held");
                        assert_eq!(
                            w.layer.flats_shared(),
                            shared_before + out.flats.uploaded,
                            "{what}: none goes within a level"
                        );
                    }
                    held_before = bytes;
                    // The renderer runs up to two frames behind.
                    w.r.completed = w.r.completed.max(w.r.issued.saturating_sub(rng.below(3)));
                    w.layer.release_due_flat(&mut w.r).expect("releases");
                    last = ids.split_off(ids.len() / 2);
                }
            }
            assert!(thinned > 5, "{what}: thinned at {thinned} changes");
            assert!(under > 10 || cap < 1_500, "{what}: {under} under the cap");
            w.settle(&what);
            for id in w.layer.take_all_flats() {
                w.r.release_flat(id).expect("held by the stub");
            }
            assert!(w.r.flats.is_empty(), "{what}: leaked");
            assert_eq!(w.r.releases().len(), w.r.next_flat as usize, "{what}");
        }
    }
}

// ---------------------------------------------------------------------
// The model and the twin.

/// The flats a layer should hold, from design/017, 018 and 027: maps from
/// path to handle for the current level, the kept one and the shared
/// flats, and the retirees with their tags.
#[derive(Default)]
struct Model {
    level: Option<f64>,
    kept_level: Option<f64>,
    levels_kept: u8,
    cap: Option<u64>,
    current: BTreeMap<u64, FlatId>,
    kept: BTreeMap<u64, FlatId>,
    shared: BTreeMap<u64, FlatId>,
    retired: Vec<(FlatId, u64)>,
    issued: u64,
}

/// How often the seeded runs met what they are for.
#[derive(Debug, Default)]
struct Seen {
    thinned: usize,
    under_cap: usize,
    swaps: usize,
    kept_over_a_change: usize,
    both_ways: usize,
    refused: usize,
    failed: usize,
    went_off: usize,
}

impl Model {
    fn retire(&mut self, ids: impl IntoIterator<Item = FlatId>) {
        let tag = self.issued;
        self.retired.extend(ids.into_iter().map(|id| (id, tag)));
    }

    /// What a request of `path` gives in a frame at `level` whose uploads
    /// so far are `pending`; a miss is pushed to them.
    fn request(&self, level: f64, path: u64, via: Via, pending: &mut Vec<(u64, Via)>) -> FlatRef {
        let map = match via {
            Via::Shared => Some(&self.shared),
            _ if self.level == Some(level) => Some(&self.current),
            _ if self.kept_level == Some(level) => Some(&self.kept),
            _ => None,
        };
        if let Some(&id) = map.and_then(|m| m.get(&path)) {
            return FlatRef::Held(id);
        }
        if let Some(i) = pending.iter().position(|&(p, _)| p == path) {
            assert_eq!(pending[i].1, via, "one entry per path and frame");
            return FlatRef::Pending(i as u32);
        }
        pending.push((path, via));
        FlatRef::Pending(pending.len() as u32 - 1)
    }

    /// A successful commit of a frame at `level` (`None` without
    /// `begin_frame`).
    fn commit(
        &mut self,
        level: Option<f64>,
        uploaded: &[(u64, Via, FlatId)],
        named: &BTreeSet<FlatId>,
        bytes: &BTreeMap<FlatId, u64>,
        seen: &mut Seen,
    ) {
        let Some(level) = level else { return };
        let changed = self.level != Some(level);
        if changed {
            let left = std::mem::take(&mut self.current);
            if self.kept_level == Some(level) {
                self.current = std::mem::replace(&mut self.kept, left);
                self.kept_level = self.level;
                seen.swaps += 1;
            } else if self.levels_kept == 2 {
                let third = std::mem::replace(&mut self.kept, left);
                self.retire(third.into_values());
                self.kept_level = self.level;
            } else {
                self.retire(left.into_values());
            }
            self.level = Some(level);
            seen.kept_over_a_change += self.shared.len();
        }
        for &(path, via, id) in uploaded {
            let map = match via {
                Via::Shared => &mut self.shared,
                _ => &mut self.current,
            };
            assert_eq!(map.insert(path, id), None, "uploaded while held");
        }
        if changed && let Some(cap) = self.cap {
            let sum: u64 = self.shared.values().map(|id| bytes[id]).sum();
            if sum > cap {
                let gone: Vec<FlatId> = self
                    .shared
                    .values()
                    .copied()
                    .filter(|id| !named.contains(id))
                    .collect();
                self.shared.retain(|_, id| named.contains(id));
                seen.thinned += usize::from(!gone.is_empty());
                self.retire(gone);
            } else if sum > 0 {
                seen.under_cap += 1;
            }
        }
    }

    /// The held flats: the current level's, the kept level's, the shared.
    fn held(&self) -> Vec<FlatId> {
        [&self.current, &self.kept, &self.shared]
            .into_iter()
            .flat_map(|m| m.values().copied())
            .collect()
    }

    /// The layer and the renderer against the model.
    fn check(&self, w: &World, what: &str) {
        assert_eq!(w.layer.level(), self.level, "{what}: level");
        assert_eq!(w.layer.shared_levels(), self.cap, "{what}: cap");
        assert_eq!(w.layer.flats_shared(), self.shared.len(), "{what}: shared");
        let held = self.held();
        assert_eq!(w.layer.flats_held(), held.len(), "{what}: held");
        let sum: u64 = held.iter().map(|id| w.r.bytes[id]).sum();
        assert_eq!(w.layer.flat_bytes_held(&w.r), Ok(sum), "{what}: bytes");
        let mut owned: BTreeSet<FlatId> = held.into_iter().collect();
        owned.extend(self.retired.iter().map(|r| r.0));
        assert_eq!(w.r.ids(), owned, "{what}: the renderer's flats");
    }
}

/// The paths of the seeded runs and the norms their keys are placed at:
/// key k is path k mod 10 at norm k / 10.
const PATHS: [u64; 10] = [0, 1, 2, 3, 4, 5, 6, CURVED, CURVED + 1, CURVED + 2];
const NORMS: [f64; 6] = [0.4, 1.0, 1.9, 4.0, 11.0, 60.0];
const KEYS: u64 = 60;

/// One request of a seeded frame: its key, and a second path its closure
/// asks for and does not place.
#[derive(Clone, Copy, Debug)]
struct Ask {
    key: u32,
    other: Option<u64>,
}

/// What one layer did with a seeded frame's requests.
#[derive(Default)]
struct Built {
    level: f64,
    wants: Vec<Want>,
    /// Each flat asked for, in order: path, entry, ref.
    given: Vec<(u64, Via, FlatRef)>,
    /// The refs of the placed misses.
    named: Vec<FlatRef>,
    makes: usize,
    refused: usize,
}

/// Requests `asks` in a frame at `norm`, each path by the entry `entry`
/// gives it; a placement refused at the frame's level is prepared by R19,
/// as the demo's frame builder does.
fn build_seeded(w: &mut World, norm: f64, asks: &[Ask], entry: impl Fn(u64) -> Via) -> Built {
    let mut b = Built {
        level: w.layer.begin_frame(norm),
        ..Built::default()
    };
    for &Ask { key, other } in asks {
        let path = PATHS[key as usize % PATHS.len()];
        let m = transform(NORMS[key as usize / PATHS.len()]);
        let want = w
            .layer
            .request_with(key, |_, flats| {
                let (r, fig) = ask(flats, path, entry(path), &mut b.makes)?;
                b.given.push((path, entry(path), r));
                if let Some(o) = other {
                    let (r, _) = ask(flats, o, entry(o), &mut b.makes)?;
                    b.given.push((o, entry(o), r));
                }
                Ok::<_, Error>(match place_for_level(&fig, m, T, flats.level()) {
                    Ok(p) => {
                        b.named.push(r);
                        let c = CheckedPlaced::new(&fig, p)?;
                        (Make::PlacedChecked(r, c), ())
                    }
                    Err(Error::Refused(_)) => {
                        b.refused += 1;
                        (Make::Prepared(prepared(path, m)), ())
                    }
                    Err(e) => return Err(e),
                })
            })
            .expect("the request succeeds");
        b.wants.push(want);
    }
    b
}

/// 150 seeded operations on a layer with sharing and on its twin without:
/// frames (repeated keys, so that rasters hit, also over a level change;
/// two paths in one closure; placements refused), committed, abandoned or
/// failing at an upload, at `rasterize_all` or at the placed batch; plain
/// commits; the setting on under any cap, off, and changed; levels kept 1
/// and 2; completions that lag; `release_due_flat`; `take_all_flats`;
/// `forget_all`. Two of the paths without curves are asked for both ways,
/// one way in any one frame.
///
/// After every operation the layer is as [`Model`] says, down to each ref
/// given and the flats the renderer holds, and each frame's level,
/// counts and rasters equal the twin's: what a frame shows does not
/// depend on the setting. [`Stub`] panics on a flat released twice or too
/// early.
///
/// Catches: every mutation named in this file but those of a panic.
#[test]
#[ignore = "sl0"]
fn model_and_twin() {
    let seeds = if cfg!(debug_assertions) { 40 } else { 400 };
    let mut seen = Seen::default();
    for seed in 0..seeds {
        run_seed(seed, &mut seen);
    }
    let Seen {
        thinned,
        under_cap,
        swaps,
        kept_over_a_change,
        both_ways,
        refused,
        failed,
        went_off,
    } = seen;
    let least = [
        thinned,
        under_cap,
        swaps,
        kept_over_a_change,
        both_ways,
        refused,
        failed,
        went_off,
    ]
    .into_iter()
    .min();
    assert!(least >= Some(seeds as usize), "{seen:?}");
}

fn run_seed(seed: u64, seen: &mut Seen) {
    let mut rng = Rng(seed);
    let mut w = World::new();
    let mut twin = World::new();
    let mut model = Model {
        levels_kept: 1,
        ..Model::default()
    };
    // Frames cluster around a zoom that jumps now and then.
    let mut zoom = 0;
    for step in 0..150 {
        let what = format!("seed {seed} step {step}");
        match rng.below(24) {
            0 | 1 => {
                let cap =
                    [None, Some(0), Some(150), Some(400), Some(NO_CAP)][rng.below(5) as usize];
                if cap.is_none() {
                    seen.went_off += usize::from(!model.shared.is_empty());
                    let gone = std::mem::take(&mut model.shared);
                    model.retire(gone.into_values());
                }
                model.cap = cap;
                w.layer.set_shared_levels(cap);
            }
            2 => {
                let n = 1 + rng.below(2) as u8;
                w.layer.set_levels_kept(n);
                twin.layer.set_levels_kept(n);
                model.levels_kept = n;
                if n == 1 {
                    let gone = std::mem::take(&mut model.kept);
                    model.retire(gone.into_values());
                    model.kept_level = None;
                }
            }
            3 if rng.below(3) == 0 => {
                // `Stage::clear`: the renderer has finished everything.
                let all = w.layer.take_all_flats();
                let held = model.held();
                assert_eq!(all[..held.len()], held, "{what}: the held first");
                let tail: BTreeSet<FlatId> = all[held.len()..].iter().copied().collect();
                let retired: BTreeSet<FlatId> = model.retired.iter().map(|r| r.0).collect();
                assert_eq!(tail, retired, "{what}: then the retirees");
                w.r.completed = w.r.issued;
                for id in all {
                    w.r.release_flat(id).expect("held by the stub");
                }
                twin.r.completed = twin.r.issued;
                for id in twin.layer.take_all_flats() {
                    twin.r.release_flat(id).expect("held by the stub");
                }
                model = Model {
                    levels_kept: model.levels_kept,
                    cap: model.cap,
                    issued: model.issued,
                    ..Model::default()
                };
            }
            4 if rng.below(3) == 0 => {
                for x in [&mut w, &mut twin] {
                    x.layer.forget_all();
                    x.r = Stub {
                        issued: x.r.issued,
                        completed: x.r.completed,
                        ..Stub::default()
                    };
                }
                model = Model {
                    levels_kept: model.levels_kept,
                    cap: model.cap,
                    issued: model.issued,
                    ..Model::default()
                };
            }
            5 | 6 => {
                // A plain commit: one prepared miss, with or without a
                // level.
                let norm = (rng.below(2) == 0).then(|| NORMS[rng.below(6) as usize]);
                let mut level = None;
                for x in [&mut w, &mut twin] {
                    level = norm.map(|n| x.layer.begin_frame(n));
                    x.layer
                        .request(1000, |_| {
                            Ok::<_, Error>((prepared(1, Transform::IDENTITY), ()))
                        })
                        .expect("the request succeeds");
                    x.layer.commit(&mut x.r).expect("commits");
                    x.issue();
                }
                model.commit(level, &[], &BTreeSet::new(), &w.r.bytes, seen);
                model.issued += 1;
            }
            _ => {
                if rng.below(3) == 0 {
                    zoom = rng.below(NORMS.len() as u64);
                }
                frame_of_both(&mut w, &mut twin, &mut model, &mut rng, zoom, seen, &what);
            }
        }
        model.check(&w, &what);
        assert_eq!(w.layer.len(), twin.layer.len(), "{what}: rasters held");
        if rng.below(3) != 0 {
            let lag = rng.below(3);
            for x in [&mut w, &mut twin] {
                x.r.completed = x.r.completed.max(x.r.issued.saturating_sub(lag));
                x.layer.release_due_flat(&mut x.r).expect("releases");
            }
            let completed = w.r.completed;
            model.retired.retain(|r| r.1 > completed);
            model.check(&w, &format!("{what}, released"));
        }
    }
}

/// One seeded frame on both layers and the model.
fn frame_of_both(
    w: &mut World,
    twin: &mut World,
    model: &mut Model,
    rng: &mut Rng,
    zoom: u64,
    seen: &mut Seen,
    what: &str,
) {
    // Keys at the zoom's norm, at times one above it, which is refused
    // or not by the frame's level.
    let mut asks = Vec::new();
    for _ in 0..1 + rng.below(8) {
        let above = u64::from(rng.below(6) == 0);
        let norm = (zoom + above).min(NORMS.len() as u64 - 1);
        let key = norm * PATHS.len() as u64 + rng.below(PATHS.len() as u64);
        assert!(key < KEYS);
        asks.push(Ask {
            key: key as u32,
            other: (rng.below(4) == 0).then(|| PATHS[rng.below(10) as usize]),
        });
    }
    let on = model.cap.is_some();
    // Paths 5 and 6 take either entry, one per frame.
    let flips = [rng.below(2) == 0, rng.below(2) == 0];
    let entry = |path: u64| match path {
        _ if !on || path >= CURVED => Via::Checked,
        5 | 6 if flips[path as usize - 5] => Via::Checked,
        _ => Via::Shared,
    };
    let norm = NORMS[zoom as usize];
    let a = build_seeded(w, norm, &asks, entry);
    let b = build_seeded(twin, norm, &asks, |_| Via::Checked);
    assert_eq!(a.level, b.level, "{what}: the level");
    assert_eq!(a.refused, b.refused, "{what}: refusals");
    let mut pending = Vec::new();
    for &(path, via, r) in &a.given {
        let want = model.request(a.level, path, via, &mut pending);
        assert_eq!(r, want, "{what}: path {path} by {via:?}");
        seen.both_ways += usize::from(via == Via::Checked && model.shared.contains_key(&path));
    }
    assert_eq!(a.makes, pending.len(), "{what}: one `make` per miss");

    match rng.below(12) {
        0 => {
            w.layer.abandon();
            twin.layer.abandon();
            return;
        }
        1 if a.makes > 0 && b.makes > 0 => {
            w.r.fail_upload_in = Some(rng.below(a.makes as u64) as usize);
            twin.r.fail_upload_in = Some(rng.below(b.makes as u64) as usize);
        }
        2 => {
            w.r.fail_rasterize_all = true;
            twin.r.fail_rasterize_all = true;
        }
        3 if !a.named.is_empty() => {
            w.r.fail_placed = true;
            twin.r.fail_placed = true;
        }
        _ => {}
    }
    let first = w.r.next_flat;
    let got = w.layer.commit_flat(&mut w.r);
    let there = twin.layer.commit_flat(&mut twin.r);
    w.r.no_failure();
    twin.r.no_failure();
    let ((rasters, flats), (twin_rasters, twin_flats)) = match (got, there) {
        (Ok(x), Ok(y)) => (x, y),
        (Err(x), Err(y)) => {
            assert_eq!(x, y, "{what}: the error");
            seen.failed += 1;
            return;
        }
        (x, y) => panic!("{what}: ok {} and {}", x.is_ok(), y.is_ok()),
    };
    seen.refused += a.refused;
    assert_eq!(flats.uploaded, pending.len(), "{what}: uploads");
    assert_eq!(
        (flats.placed, flats.placed_segments),
        (twin_flats.placed, twin_flats.placed_segments),
        "{what}: placed"
    );
    assert_eq!(
        (rasters.prepared, rasters.segments),
        (twin_rasters.prepared, twin_rasters.segments),
        "{what}: prepared"
    );
    for (i, (&x, &y)) in a.wants.iter().zip(&b.wants).enumerate() {
        assert_eq!(
            w.r.rasters[&rasters[x].0], twin.r.rasters[&twin_rasters[y].0],
            "{what}: raster {i}"
        );
    }
    let id_of = |r: &FlatRef| match *r {
        FlatRef::Held(id) => id,
        FlatRef::Pending(i) => FlatId(first + i),
    };
    let named: BTreeSet<FlatId> = a.named.iter().map(id_of).collect();
    let uploaded: Vec<(u64, Via, FlatId)> = pending
        .iter()
        .enumerate()
        .map(|(i, &(path, via))| (path, via, FlatId(first + i as u32)))
        .collect();
    model.commit(Some(a.level), &uploaded, &named, &w.r.bytes, seen);
    w.issue();
    twin.issue();
    model.issued += 1;
}
