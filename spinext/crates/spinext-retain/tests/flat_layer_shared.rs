// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/027 step s0 as design/032 step a1 changes it: paths without
//! curves held once for every level, with nothing asked of the caller.
//!
//! **The claim** (design/027 section 1): the flat of a path without a
//! curve command is the same at every level but for the level it carries.
//!
//! - `a_marked_flat_is_the_flat_of_every_level`: hand-made paths at the
//!   extremes of R19b, at every power of two an `f64` holds, field by
//!   field, errors included.
//! - `a_marked_flat_is_the_flat_of_every_level_seeded`: seeded paths over
//!   the whole range of scales, at seeded levels.
//! - `segment_limit_does_not_read_the_level`: 2^20 and 2^20 + 1 lines.
//! - `curves_do_read_the_level`: the claim is not vacuous.
//!
//! **The layer** (design/032 sections 2, 3 and 5), against [`Stub`], a
//! `FlatRenderer` that logs its calls, keeps what each raster holds, fails
//! on demand, and panics when a flat is released while a frame can still
//! use it or is released twice.
//!
//! - The request: `one_upload_serves_three_levels`,
//!   `request_path_gives_flattens_outcome`,
//!   `served_figures_place_as_a_fresh_flattening`,
//!   `marked_witness_of_another_level_is_served_at_the_frames`,
//!   `unmarked_witness_of_another_level_is_refused`,
//!   `two_entries_in_one_frame`, `held_by_one_entry_found_by_another`,
//!   `panics_without_begin_frame`, `first_of_two_shared_paths_is_placed`.
//! - What is held: `level_change_leaves_shared_flats`,
//!   `scene_of_lines_only`, `take_all_flats_order`,
//!   `forget_all_forgets_shared_flats`, `failed_commits_change_nothing`,
//!   `abandon_drops_pending_shared_uploads`.
//! - The setting: `setting_reads_back_and_survives`,
//!   `going_on_leaves_the_levels_flats`,
//!   `going_off_retires_every_shared_flat`,
//!   `set_shared_levels_panics_inside_a_frame`, and with it off, or with
//!   no marked witness, nothing is counted, held or removed that is not
//!   today: `default_layer_is_today`, `off_is_today`.
//! - The cap: `cap_counts_the_commits_uploads`,
//!   `cap_acts_only_at_a_level_change`, `cap_acts_at_a_swap`,
//!   `cap_keeps_what_placed_misses_name`, `cap_at_a_plain_commit`,
//!   `thinned_bytes_leave_the_sum`, `client_that_mints_paths`.
//! - The bit table: `the_bit_table_only_orders_searches`, against
//!   [`Model`], which has none.
//! - `model_and_twin`: seeded operations on a layer with sharing against
//!   [`Model`], written from the designs' text, and against a second layer
//!   without sharing whose rasters must be equal.
//!
//! Each test's comment names the mutations it is meant to catch. Where
//! the design's text leaves the behaviour open, the reading a check
//! depends on is marked `READING`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};

use spinext_core::flat::{CheckedFlat, CheckedPlaced, FlatFigures, place_figures};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, Fill, FillRule, FlatPath, Frame, Intermediates, Path, Placed, Point, PreparedFill,
    RasterBytes, RasterId, RasterValue, Refusal, Renderer, Target, TileSize, TimelineValue,
    Transform, flatten, prepare, transform_flat,
};
use spinext_retain::{CommittedFlats, FlatRef, Flats, Layer, Make, Want};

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
// The claim, on `spinext-core`.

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

/// A level no frame has, for a first flattening: finite, and no power of
/// two.
const FAR: f64 = f64::MAX;

/// `path` marked at [`FAR`] against `path` at `level`: the same error, or
/// flats and figures equal but for the level, each carrying its own.
fn check_level(path: &Path, far: &Result<CheckedFlat, Error>, level: f64, what: &str) {
    let at_level = flatten(path, FillRule::EvenOdd, level).and_then(CheckedFlat::new);
    match (far, &at_level) {
        (Ok(s), Ok(l)) => {
            assert!(s.every_level(), "{what}: the mark");
            assert_eq!(s.figures().level.to_bits(), FAR.to_bits());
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
            "{what}: far {:?}, at {level:e} {:?}",
            s.as_ref().map(|_| ()),
            l.as_ref().map(|_| ())
        ),
    }
}

fn at_far(path: &Path) -> Result<CheckedFlat, Error> {
    CheckedFlat::flatten(path, FillRule::EvenOdd, FAR)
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

/// Every path of [`extremes`] at [`FAR`] has the outcome the table gives
/// it, and equals its flat at each of the 2,098 powers of two an `f64`
/// holds (every level `begin_frame` can give) and at levels that are no
/// power of two; its stored points are its `MoveTo` and `LineTo`
/// commands.
///
/// Catches: a rule of `flatten` or `validate_flat` that reads the level
/// for a line; a path here without the mark.
#[test]
fn a_marked_flat_is_the_flat_of_every_level() {
    let mut levels: Vec<f64> = (-1074..=1023).map(p2).collect();
    levels.extend([down(f64::MAX), 0.1, 3.0, 1e300, up(p2(-1074))]);
    for (what, path, want) in extremes() {
        let s = at_far(&path);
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
fn a_marked_flat_is_the_flat_of_every_level_seeded() {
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
        let s = at_far(&path);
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
        let s = at_far(&path);
        assert_eq!(s.as_ref().err(), want.as_ref(), "{n} lines");
        for level in [p2(-1074), 1.0, p2(1023)] {
            check_level(&path, &s, level, &format!("{n} lines"));
        }
    }
}

/// Curved paths do depend on the level: at [`FAR`] an ordinary curve is F2's
/// error, and at two levels its stored points differ. Without this the
/// comparisons above could pass on a `flatten` that ignores its level.
#[test]
fn curves_do_read_the_level() {
    let path = path_of(CURVED);
    assert!(matches!(at_far(&path), Err(Error::TooManySegments { .. })));
    let [a, b] =
        [2.0, 64.0].map(|l| flatten(&path, FillRule::NonZero, l).expect("an ordinary curve"));
    assert!(same_flat(&a, &b).is_err(), "levels 2 and 64");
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
    /// The flats uploaded with a marked witness while the setting was on
    /// ([`World::share`]), which the layer should hold as shared; kept
    /// after their release.
    shared: BTreeSet<FlatId>,
    sharing: bool,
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

    /// The flats held that were uploaded as shared.
    fn shared_ids(&self) -> BTreeSet<FlatId> {
        self.shared.intersection(&self.ids()).copied().collect()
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

    fn upload_checked(&mut self, flat: &CheckedFlat) -> Result<FlatId, Error> {
        let id = self.upload_flat(flat.path())?;
        if self.sharing && flat.every_level() {
            self.shared.insert(id);
        }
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

/// The flat of path `id` at `level`, with a witness never marked.
fn checked(id: u64, level: f64) -> Result<CheckedFlat, Error> {
    CheckedFlat::new(flatten(&path_of(id), FillRule::NonZero, level)?)
}

/// The same with the witness that is marked for a path without a curve.
fn marked(id: u64, level: f64) -> Result<CheckedFlat, Error> {
    CheckedFlat::flatten(&path_of(id), FillRule::NonZero, level)
}

/// The figures a fresh flattening of path `id` at `level` has: what every
/// request of it in a frame of that level must give.
fn fresh(id: u64, level: f64) -> FlatFigures {
    *checked(id, level).expect("flattens").figures()
}

/// `flat_bytes` of path `id`, without a curve, should the stub give it
/// handle `flat`.
fn shared_bytes_of(id: u64, flat: u32) -> u64 {
    assert!(id < CURVED);
    bytes_of(checked(id, 1.0).expect("flattens").path(), FlatId(flat))
}

/// Which entry a request takes, and with which witness.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Via {
    /// `request_path`.
    Path,
    /// `request_flat_checked` with `CheckedFlat::flatten` at the frame's
    /// level.
    Marked,
    /// The same at this level, whatever the frame's is.
    MarkedAt(f64),
    /// `request_flat_checked` with `CheckedFlat::new`, as callers that
    /// know nothing of the mark write it.
    Checked,
    /// `request_flat`.
    Plain,
}

impl Via {
    /// Whether an upload by this entry of a path without a curve is
    /// shared, with the setting on.
    fn marks(self) -> bool {
        matches!(self, Via::Path | Via::Marked | Via::MarkedAt(_))
    }
}

/// `request_path` of path `id`.
fn by_path(flats: &mut Flats<'_>, id: u64) -> Result<(FlatRef, FlatFigures), Error> {
    flats.request_path(id, &path_of(id), FillRule::NonZero)
}

/// One request of path `id`, counting the calls of its closure, which
/// `request_path` has none of.
fn ask(
    flats: &mut Flats<'_>,
    id: u64,
    via: Via,
    makes: &mut usize,
) -> Result<(FlatRef, FlatFigures), Error> {
    match via {
        Via::Path => by_path(flats, id),
        Via::Marked => flats.request_flat_checked(id, |level| {
            *makes += 1;
            marked(id, level)
        }),
        Via::MarkedAt(level) => flats.request_flat_checked(id, |_| {
            *makes += 1;
            marked(id, level)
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

/// The placement of figures at `norm`, which fits their level.
fn placed_at(fig: &FlatFigures, norm: f64) -> CheckedPlaced {
    let p = place_figures(fig, transform(norm), T).expect("places");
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
    /// A layer as `Layer::new` makes it: sharing is on.
    fn new() -> World {
        World {
            layer: L::new(),
            r: Stub {
                sharing: true,
                ..Stub::default()
            },
            key: 0,
        }
    }

    /// A layer with sharing off.
    fn off() -> World {
        let mut w = World::new();
        w.share(None);
        w
    }

    /// A layer with sharing on under `cap`, at levels kept `kept`.
    fn on(cap: u64, kept: u8) -> World {
        let mut w = World::new();
        w.layer.set_levels_kept(kept);
        w.share(Some(cap));
        w
    }

    /// `set_shared_levels`, of which the stub is told.
    fn share(&mut self, cap: Option<u64>) {
        self.layer.set_shared_levels(cap);
        self.r.sharing = cap.is_some();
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
                    assert_eq!(fig, fresh(id, level), "path {id} by {via:?}");
                    out.refs.push(r);
                    out.figs.push(fig);
                    let c = placed_at(&fig, norm);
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
    /// holds is held, and those uploaded as shared are shared.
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
    via(Via::Path, ids)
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

/// The entries whose witness fits any frame.
const ENTRIES: [Via; 4] = [Via::Path, Via::Marked, Via::Checked, Via::Plain];

/// Path 7 twice in a frame at level 2 is one upload; frames at levels 4
/// and 16 find it held, with the same handle and no upload; each time the
/// figures given are those of a flattening at that frame's level
/// ([`World::build`] checks each), and each frame's rasters are those of a
/// layer that flattens at the frame's level, whose uploads are three. By
/// both entries that give a mark, at levels kept 1 and 2.
///
/// Catches: the map keyed by the level; a hit calling `make`; the
/// frame's uploads not searched; shared flats retired with a level; the
/// figures given with the level of the first flattening.
#[test]
fn one_upload_serves_three_levels() {
    for (kept, entry) in [
        (1, Via::Path),
        (2, Via::Path),
        (1, Via::Marked),
        (2, Via::Marked),
    ] {
        let mut w = World::on(NO_CAP, kept);
        let mut today = World::off();
        today.layer.set_levels_kept(kept);
        let mut uploads = (0, 0);
        for (i, (norm, level)) in [(1.5, 2.0), (3.0, 4.0), (12.0, 16.0)]
            .into_iter()
            .enumerate()
        {
            let out = w.frame(norm, &via(entry, &[7, 7]));
            assert_eq!(out.level, level);
            let first = usize::from(i == 0);
            assert_eq!(out.flats.uploaded, first, "{norm}");
            assert_eq!(out.makes, first * usize::from(entry != Via::Path));
            if i == 0 {
                assert_eq!(out.refs, [FlatRef::Pending(0); 2]);
            } else {
                assert_eq!(out.refs, [FlatRef::Held(FlatId(0)); 2], "{norm}");
            }
            let levels = [out.figs[0].level, out.figs[1].level];
            assert_eq!(levels, [level; 2], "{norm}: the figures' level");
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

/// `request_path` of every path of [`extremes`] and of a curved one, by
/// both rules, with sharing on and off, gives the figures `flatten` and
/// the checks give at the frame's level, or their error, by which nothing
/// is held; the next request of a path that failed fails again. In a frame
/// at another level the flats without a curve are found held.
///
/// Catches: the rule not passed on; an error renamed, or a path that
/// failed left pending; a path without a segment, or without a command,
/// not held.
#[test]
fn request_path_gives_flattens_outcome() {
    let mut paths: Vec<(&str, Path, bool)> = extremes()
        .into_iter()
        .map(|(what, path, _)| (what, path, true))
        .collect();
    paths.push(("curved", path_of(CURVED), false));
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        for on in [true, false] {
            let mut w = if on { World::new() } else { World::off() };
            for (frame, norm) in [1.5, 3.0].into_iter().enumerate() {
                let level = w.layer.begin_frame(norm);
                let (mut pending, mut lines, mut curves) = (0, 0, 0);
                for (i, (what, path, free)) in paths.iter().enumerate() {
                    let id = i as u64;
                    let want = CheckedFlat::flatten(path, rule, level).map(|c| *c.figures());
                    let key = (frame * paths.len() + i) as u32;
                    let done = w.layer.request_with(key, |_, flats| {
                        for _ in 0..2 {
                            let got: Result<(FlatRef, FlatFigures), Error> =
                                flats.request_path(id, path, rule);
                            match (got, &want) {
                                (Ok((r, fig)), Ok(want)) => {
                                    assert_eq!(same_figures(&fig, want), Ok(()), "{what}");
                                    assert_eq!(fig.level, level, "{what}");
                                    let found = matches!(r, FlatRef::Held(_));
                                    assert_eq!(found, on && frame > 0 && *free, "{what}");
                                    if !found {
                                        assert_eq!(r, FlatRef::Pending(pending), "{what}");
                                    }
                                }
                                (Err(got), Err(want)) => assert_eq!(got, *want, "{what}"),
                                (got, _) => panic!("{what}: {got:?}"),
                            }
                        }
                        Ok::<_, Error>((Make::Prepared(prepared(1, Transform::IDENTITY)), ()))
                    });
                    assert!(done.is_ok(), "{what}");
                    if want.is_ok() {
                        lines += usize::from(*free);
                        curves += usize::from(!free);
                        pending += u32::from(!(on && frame > 0 && *free));
                    }
                }
                let (_, flats) = w.layer.commit_flat(&mut w.r).expect("commits");
                assert_eq!(flats.uploaded, pending as usize);
                w.issue();
                w.settle("outcomes");
                assert_eq!(w.layer.flats_shared(), if on { lines } else { 0 });
                assert_eq!(w.layer.flats_held(), lines + curves);
                assert!(lines > 10 && curves == 1);
            }
        }
    }
}

/// How a placement came out, for the counts below.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Outcome {
    Placed,
    /// Refused by G2, which reads the level.
    ByLevel,
    /// Refused by a check that does not.
    ByAnother,
    /// Not finite.
    Error,
}

/// Seeded paths without curves asked for in frames at three levels, the
/// first time by a marked witness made at the frame's level, below it or
/// above it: every time the figures are bit for bit those of a fresh
/// flattening at the frame's level, and placing them under seeded
/// transforms gives what placing the fresh ones gives, integers, witness
/// and the name of a refusal. The norms are in the level's band, at it,
/// the next f64 above it and far over it.
///
/// Catches: a level left as the witness has it, which G2 then reads; the
/// layer checking norms itself.
#[test]
fn served_figures_place_as_a_fresh_flattening() {
    let count = if cfg!(debug_assertions) { 400 } else { 4_000 };
    let mut rng = Rng(3202);
    let paths: Vec<Path> = (0..count)
        .map(|_| {
            let scale = rng.range(-4, 14);
            seeded_path(&mut rng, scale)
        })
        .collect();
    let mut w = World::on(NO_CAP, 1);
    let mut counts: BTreeMap<Outcome, usize> = BTreeMap::new();
    let mut key = 0;
    for (frame, norm) in [1.5, 3.0, 0.4].into_iter().enumerate() {
        let level = w.layer.begin_frame(norm);
        for (id, path) in paths.iter().enumerate() {
            key += 1;
            let made_at = [level, 0.125, 1024.0][id % 3];
            let cases: Vec<(Transform, [f64; 2])> = (0..8)
                .map(|case| {
                    let mut m = [rng.unit(), rng.unit(), rng.unit(), rng.unit()].map(|v| v * level);
                    match case {
                        0 => m = [level, 0.0, 0.0, 0.0],
                        1 => m = [0.0, up(level), 0.0, 0.0],
                        2 => m = m.map(|v| v * 3.0),
                        3 => m[rng.below(4) as usize] = f64::NAN,
                        _ => m = m.map(|v| v * 0.5),
                    }
                    let mut t = [rng.unit(), rng.unit()].map(|v| v * 64.0);
                    if case == 4 {
                        t[0] = p2(rng.range(10, 60));
                    }
                    (Transform::new(m[0], m[1], m[2], m[3]), t)
                })
                .collect();
            let own = CheckedFlat::flatten(path, FillRule::EvenOdd, level).expect("flattens");
            let own = own.figures();
            w.layer
                .request_with(key, |_, flats| {
                    let (r, fig) = flats.request_flat_checked(id as u64, |_| {
                        CheckedFlat::flatten(path, FillRule::EvenOdd, made_at)
                    })?;
                    assert_eq!(matches!(r, FlatRef::Held(_)), frame > 0, "path {id}");
                    assert_eq!(same_figures(&fig, own), Ok(()), "path {id}");
                    assert_eq!(fig.level.to_bits(), level.to_bits(), "path {id}");
                    for (m, t) in cases {
                        let (got, want) = (place_figures(&fig, m, t), place_figures(own, m, t));
                        assert_eq!(got, want, "path {id}: {m:?} {t:?}");
                        let outcome = match got {
                            Ok(p) => {
                                let witness = CheckedPlaced::new(&fig, p);
                                assert_eq!(witness, CheckedPlaced::new(own, p), "path {id}");
                                Outcome::Placed
                            }
                            Err(Error::Refused(Refusal::Level)) => Outcome::ByLevel,
                            Err(Error::Refused(_)) => Outcome::ByAnother,
                            Err(_) => Outcome::Error,
                        };
                        *counts.entry(outcome).or_default() += 1;
                    }
                    Ok::<_, Error>((Make::Prepared(prepared(1, Transform::IDENTITY)), ()))
                })
                .expect("the request succeeds");
        }
        w.layer.commit_flat(&mut w.r).expect("commits");
        w.issue();
        w.settle("placed");
        assert_eq!(w.layer.flats_shared(), paths.len());
    }
    for kind in [
        Outcome::Placed,
        Outcome::ByLevel,
        Outcome::ByAnother,
        Outcome::Error,
    ] {
        let n = counts.get(&kind).copied().unwrap_or(0);
        assert!(n > count / 10, "{kind:?}: {n}: {counts:?}");
    }
}

/// Path 7 by a marked witness made at a level below the frame's and above
/// it (a power of two, the next f64, any other, the least and the largest
/// there are), for each of: the first request, a second in the same
/// closure, one in another closure of the frame, a later frame's, and
/// frames at a higher and at a lower level. Each is given with the frame's
/// level, so that a norm of exactly that level is placed and the next f64
/// above refused by G2; and the frame's rasters, counts and bytes held are
/// those of a layer whose witness was made at the frame's level.
///
/// Catches: "the level written only on a shared-map hit" (the first
/// request, or a pending one, then places by the witness's level: a norm
/// that fits is refused below, one that does not is placed above); a
/// marked witness refused, as an unmarked one is.
#[test]
fn marked_witness_of_another_level_is_served_at_the_frames() {
    let g2 = |fig: &FlatFigures, level: f64, what: &str| {
        assert_eq!(*fig, fresh(7, level), "{what}");
        let at = |norm: f64| place_figures(fig, Transform::new(norm, 0.0, 0.0, 0.0), T);
        assert!(at(level).is_ok(), "{what}: at the level");
        let over = Err(Error::Refused(Refusal::Level));
        assert_eq!(at(up(level)), over, "{what}: over it");
    };
    let least = f64::from_bits(1);
    for made_at in [1.0, down(2.0), 0.3, least, 4.0, up(2.0), 3.0, FAR] {
        let what = format!("made at {made_at:e}");
        let mut w = World::on(NO_CAP, 1);
        let mut own = World::on(NO_CAP, 1);
        for (world, entry) in [(&mut w, Via::MarkedAt(made_at)), (&mut own, Via::Marked)] {
            world.layer.begin_frame(1.5);
            let mut makes = 0;
            for key in [1001, 1002] {
                world
                    .layer
                    .request_with(key, |_, flats| {
                        let (r, fig) = ask(flats, 7, entry, &mut makes)?;
                        g2(&fig, 2.0, &format!("{what}, key {key}"));
                        let (again, fig) = ask(flats, 7, entry, &mut makes)?;
                        g2(&fig, 2.0, &format!("{what}, key {key}, again"));
                        assert_eq!([r, again], [FlatRef::Pending(0); 2], "{what}");
                        let c = placed_at(&fig, 1.5);
                        Ok::<_, Error>((Make::PlacedChecked(r, c), ()))
                    })
                    .expect("the request succeeds");
            }
            assert_eq!(makes, 1, "{what}");
        }
        let mut fills = Vec::new();
        for world in [&mut w, &mut own] {
            let (rasters, flats) = world.layer.commit_flat(&mut world.r).expect("commits");
            assert_eq!((flats.uploaded, flats.placed), (1, 2), "{what}");
            let of = |i: usize| world.r.rasters[&rasters.rasters[i].0].clone();
            fills.push([of(0), of(1)]);
            world.issue();
            world.settle(&what);
        }
        assert_eq!(fills[0], fills[1], "{what}: the first frame's rasters");
        for (norm, level) in [(1.6, 2.0), (3.0, 4.0), (0.4, 0.5)] {
            let out = w.frame(norm, &[(7, Via::MarkedAt(made_at)); 2]);
            let there = own.frame(norm, &[(7, Via::Marked); 2]);
            assert_eq!(held(&out.refs), flat_ids(&[0, 0]), "{what}");
            assert_eq!((out.level, out.makes), (level, 0), "{what}");
            for fig in &out.figs {
                g2(fig, level, &format!("{what}, held, at {level}"));
            }
            assert_eq!(out.fills, there.fills, "{what}: the rasters at {level}");
            assert_eq!(out.flats, there.flats, "{what}: the counts at {level}");
            assert_eq!(w.settle(&what), []);
            assert_eq!(own.settle(&what), []);
            assert_eq!(
                w.layer.flat_bytes_held(&w.r),
                own.layer.flat_bytes_held(&own.r),
                "{what}: bytes held"
            );
        }
    }
}

/// A witness made at another level than the frame's is
/// `Error::InvalidFlatPath` when it is not marked (path 7 by
/// `CheckedFlat::new`; a curved path by either constructor), and when it
/// is marked but the setting is off; nothing is held: the closure can ask
/// again for upload 0, and the commit uploads only that.
///
/// Catches: the check left out for every witness, or made to read the path
/// for curves; a marked witness accepted with the setting off, where it
/// would be held at a level that is not its own; the upload pushed before
/// the check.
#[test]
fn unmarked_witness_of_another_level_is_refused() {
    type Made = fn(u64, f64) -> Result<CheckedFlat, Error>;
    let cases: [(&str, bool, u64, Made); 6] = [
        ("on, unmarked", true, 7, checked),
        ("on, curved, by new", true, CURVED, checked),
        ("on, curved, by flatten", true, CURVED, marked),
        ("off, unmarked", false, 7, checked),
        ("off, marked", false, 7, marked),
        ("off, curved", false, CURVED, marked),
    ];
    for (what, on, id, made) in cases {
        for level in [1.0, down(2.0), up(2.0), 4.0] {
            let mut w = if on { World::new() } else { World::off() };
            w.layer.begin_frame(1.5);
            w.layer
                .request_with(1, |_, flats| {
                    let got = flats.request_flat_checked(id, |_| made(id, level));
                    assert_eq!(got, Err(Error::InvalidFlatPath), "{what}: {level:e}");
                    let (r, fig) = by_path(flats, 7)?;
                    assert_eq!(r, FlatRef::Pending(0), "{what}: {level:e}");
                    let c = placed_at(&fig, 1.5);
                    Ok::<_, Error>((Make::PlacedChecked(r, c), ()))
                })
                .expect("the request succeeds");
            let (_, flats) = w.layer.commit_flat(&mut w.r).expect("commits");
            assert_eq!(flats.uploaded, 1, "{what}: {level:e}");
            w.issue();
            w.settle("after a refusal");
            assert_eq!(w.layer.flats_shared(), usize::from(on), "{what}");
        }
    }
}

/// One path by two entries in one frame, every pair of them, in one
/// closure or in two, is one upload: the second request finds it pending
/// and calls no closure. The upload is shared when the entry that made it
/// gave a mark and the path has no curve, whatever the second is; by the
/// next frame every entry finds it held.
///
/// Catches: a pending upload found only by the entry that made it; an
/// upload marked, or unmarked, by a later request.
#[test]
fn two_entries_in_one_frame() {
    for id in [7, CURVED] {
        for first in ENTRIES.into_iter().chain([Via::MarkedAt(4.0)]) {
            if id == CURVED && first == Via::MarkedAt(4.0) {
                // Refused: it has no mark.
                continue;
            }
            for (second, one_closure) in ENTRIES.into_iter().flat_map(|v| [(v, true), (v, false)]) {
                let what = format!("{id} by {first:?}, {second:?}, one closure: {one_closure}");
                let mut w = World::on(NO_CAP, 1);
                let mut makes = 0;
                if one_closure {
                    w.layer.begin_frame(1.5);
                    w.layer
                        .request_with(1000, |_, flats| {
                            let a = ask(flats, id, first, &mut makes)?;
                            let b = ask(flats, id, second, &mut makes)?;
                            assert_eq!(a, (FlatRef::Pending(0), fresh(id, 2.0)), "{what}");
                            assert_eq!(b, a, "{what}");
                            let c = placed_at(&b.1, 1.5);
                            Ok::<_, Error>((Make::PlacedChecked(b.0, c), ()))
                        })
                        .expect("the request succeeds");
                    let (_, flats) = w.layer.commit_flat(&mut w.r).expect("commits");
                    assert_eq!(flats.uploaded, 1, "{what}");
                    w.issue();
                } else {
                    let out = w.frame(1.5, &[(id, first), (id, second)]);
                    assert_eq!(out.refs, [FlatRef::Pending(0); 2], "{what}");
                    assert_eq!(out.flats.uploaded, 1, "{what}");
                    makes = out.makes;
                }
                assert_eq!(makes, usize::from(first != Via::Path), "{what}");
                w.settle(&what);
                let shares = usize::from(first.marks() && id != CURVED);
                assert_eq!(w.layer.flats_shared(), shares, "{what}");
                let out = w.frame(1.6, &ENTRIES.map(|v| (id, v)));
                assert_eq!(held(&out.refs), flat_ids(&[0; 4]), "{what}");
                assert_eq!(out.makes, 0, "{what}");
            }
        }
    }
}

/// Path 7 held through one entry and asked for by another. At the same
/// level it is found, whichever map holds it. At the next level a shared
/// one is found still; one held at the level left is uploaded by the
/// second entry, as shared if that gives a mark, and the level's goes.
///
/// Catches: an unmarked request that searches the level's map alone, or a
/// marked one the shared map alone; a flat moved between the maps by a
/// request.
#[test]
fn held_by_one_entry_found_by_another() {
    for first in ENTRIES {
        for second in ENTRIES {
            let what = format!("{first:?}, then {second:?}");
            let mut w = World::on(NO_CAP, 1);
            w.frame(1.5, &[(7, first)]);
            assert_eq!(w.layer.flats_shared(), usize::from(first.marks()));
            let out = w.frame(1.6, &[(7, second)]);
            assert_eq!(held(&out.refs), [FlatId(0)], "{what}");
            assert_eq!((out.makes, out.flats.uploaded), (0, 0), "{what}");
            assert_eq!(w.settle(&what), []);
            assert_eq!(w.layer.flats_shared(), usize::from(first.marks()));
            let out = w.frame(3.0, &[(7, second)]);
            let gone = w.settle(&what);
            if first.marks() {
                assert_eq!(held(&out.refs), [FlatId(0)], "{what}: over a level");
                assert_eq!(gone, [], "{what}");
                assert_eq!(w.layer.flats_shared(), 1, "{what}");
            } else {
                assert_eq!(out.refs, [FlatRef::Pending(0)], "{what}: over a level");
                assert_eq!(gone, [FlatId(0)], "{what}");
                let shares = usize::from(second.marks());
                assert_eq!(w.layer.flats_shared(), shares, "{what}");
            }
        }
    }
}

/// READING: as its siblings, `request_path` panics in a frame without
/// `begin_frame`, for a path held as shared too (there is no level to give
/// its figures with, and an upload would be held by nothing).
#[test]
fn panics_without_begin_frame() {
    let mut w = World::on(NO_CAP, 1);
    // Held, so that only the missing level can be the reason.
    w.frame(1.5, &shared(&[7]));
    let mut asked = 0;
    for (key, entry) in ENTRIES.into_iter().enumerate() {
        for id in [7, 8] {
            let _ = w.layer.request_with(900 + key as u32, |_, flats| {
                asked += 1;
                let without = panics(|| {
                    let _ = ask(flats, id, entry, &mut 0);
                });
                assert!(without, "{entry:?} of {id}: no panic");
                Err::<(Make, ()), _>(Error::InvalidFlatPath)
            });
        }
    }
    assert_eq!(asked, 8);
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
                w.layer.begin_frame(norm);
                key += 1;
                let mut want_n = 0;
                let want = w
                    .layer
                    .request_with(key, |_, flats| {
                        let (r, fig) = by_path(flats, first)?;
                        by_path(flats, second)?;
                        want_n = fig.segments as usize;
                        let p = placed_at(&fig, norm);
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

/// Paths 1, 2 and curved C, C + 1, all by `request_path`, over the levels
/// 2, 4, 16 and back to 4: at levels kept 1 each change retires the two curved flats
/// alone; at 2 the third level retires level 2's two and the return is a
/// swap that retires none. The shared flats stay, with their handles,
/// their counts and their bytes, and are uploaded once.
///
/// Catches: a curved path held as shared, or one without a curve at its
/// level; shared flats in a level's map or sum; a level change zeroing
/// the shared sum, or a swap moving it; `flats_held` or
/// `flat_bytes_held` leaving them out, or counting them twice.
#[test]
fn level_change_leaves_shared_flats() {
    let c = CURVED;
    let asks = via(Via::Path, &[1, c, 2, c + 1]);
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
fn take_all_flats_order() {
    let c = CURVED;
    let mut w = World::on(NO_CAP, 2);
    w.frame(1.5, &[(c + 2, Via::Checked), (5, Via::Path)]);
    w.frame(3.0, &[(c + 1, Via::Checked), (3, Via::Path)]);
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
        sharing: true,
        ..Stub::default()
    };
    let out = w.frame(3.0, &shared(&[2, 1]));
    assert_eq!(out.flats.uploaded, 2);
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
            w.share(Some(0));
            let before = (
                w.r.ids(),
                w.layer.flats_held(),
                w.layer.flats_shared(),
                w.layer.flat_bytes_held(&w.r),
                w.layer.level(),
            );
            let norm = if swap { 0.9 } else { 12.0 };
            let asks = [
                (1, Via::Path),
                (3, Via::Path),
                (c, Via::Checked),
                (1, Via::Path),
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

/// An abandoned frame's shared uploads are dropped, whether by `abandon`,
/// by a closure's error or by `flatten`'s in `request_path`; the next
/// frame flattens again for upload 0, and may ask through another entry.
#[test]
fn abandon_drops_pending_shared_uploads() {
    let mut w = World::on(NO_CAP, 1);
    w.build(1.5, &shared(&[1, 2]));
    w.layer.abandon();
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (0, 0));
    let nan = polygon(&[(0.0, 0.0), (f64::NAN, 1.0)]);
    let own = Err(Error::ExtentOutOfRange);
    let of_flatten = Err(Error::NonFinitePoint { command: 1 });
    for (by_closure, want) in [(true, own), (false, of_flatten)] {
        w.build(1.5, &shared(&[1]));
        let failed = w.layer.request_with(99, |_, flats| {
            let got: Result<(FlatRef, FlatFigures), Error> = if by_closure {
                flats.request_flat_checked(2, |_| Err(Error::ExtentOutOfRange))
            } else {
                flats.request_path(2, &nan, FillRule::NonZero)
            };
            got?;
            Ok::<_, Error>((Make::Prepared(prepared(2, Transform::IDENTITY)), ()))
        });
        assert_eq!(failed, want, "by a closure: {by_closure}");
        assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (0, 0));
    }
    let out = w.frame(1.5, &[(2, Via::Path), (1, Via::Checked)]);
    assert_eq!(out.refs, [FlatRef::Pending(0), FlatRef::Pending(1)]);
    assert_eq!(out.flats.uploaded, 2);
    w.settle("after abandoned frames");
    assert_eq!(w.layer.flats_shared(), 1);
}

// ---------------------------------------------------------------------
// The setting.

/// On by default with a cap of 16 MB; `Some(cap)` and `None` read back; the setting stays
/// over `take_all_flats`, `forget_all`, `abandon` and `set_levels_kept`,
/// and does not change levels kept. Changing the cap retires nothing by
/// itself.
#[test]
fn setting_reads_back_and_survives() {
    let mut layer = L::new();
    assert_eq!(layer.shared_levels(), Some(16_000_000), "on by default");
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
    w.share(Some(0));
    assert_eq!(w.layer.flats_shared(), 2, "a lower cap waits for a commit");
    assert_eq!(w.settle("a lower cap"), []);
}

/// READING: "between frames" is `set_levels_kept`'s: a call after
/// `begin_frame` panics, before its commit or `abandon`.
#[test]
fn set_shared_levels_panics_inside_a_frame() {
    for cap in [None, Some(0), Some(NO_CAP)] {
        let mut layer = L::new();
        // Between frames it does not.
        layer.set_shared_levels(cap);
        layer.begin_frame(3.0);
        assert!(panics(|| layer.set_shared_levels(cap)), "{cap:?}");
    }
}

/// Off, paths 1 and 2 asked for by marked witnesses are held at the
/// level. Going on leaves them there: a request finds the level's flat
/// and uploads nothing, and nothing is shared. The next level uploads
/// path 1 as shared and retires the level's two.
///
/// Catches: with the setting off, a marked witness held as shared; going
/// on moving or retiring the level's flats; with it on, a request that
/// searches the shared map alone.
#[test]
fn going_on_leaves_the_levels_flats() {
    for entry in [Via::Path, Via::Marked] {
        let mut w = World::off();
        w.frame(1.5, &via(entry, &[1, 2]));
        assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (2, 0));
        w.share(Some(NO_CAP));
        assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (2, 0));
        let out = w.frame(1.5, &via(entry, &[1]));
        assert_eq!(held(&out.refs), [FlatId(0)], "{entry:?}");
        assert_eq!(w.settle("the same level"), []);
        assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (2, 0));
        let out = w.frame(3.0, &via(entry, &[1]));
        assert_eq!(out.refs, [FlatRef::Pending(0)], "{entry:?}");
        assert_eq!(w.settle("the level left"), flat_ids(&[0, 1]));
        assert_eq!(w.layer.flats_shared(), 1);
        let out = w.frame(12.0, &via(entry, &[1]));
        assert_eq!(held(&out.refs), [FlatId(2)], "{entry:?}");
    }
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
fn going_off_retires_every_shared_flat() {
    let mut w = World::on(NO_CAP, 1);
    let asks = [(1, Via::Path), (CURVED, Via::Checked), (2, Via::Path)];
    w.frame(1.5, &asks);
    w.frame(1.5, &asks);
    w.r.completed = 1;
    let rasters = w.layer.len();
    w.share(None);
    assert_eq!(w.layer.shared_levels(), None);
    assert_eq!((w.layer.flats_held(), w.layer.flats_shared()), (1, 0));
    assert_eq!(w.layer.flat_bytes_held(&w.r), Ok(w.r.bytes[&FlatId(1)]));
    assert_eq!((w.layer.level(), w.layer.len()), (Some(2.0), rasters));
    w.layer.release_due_flat(&mut w.r).expect("releases");
    assert_eq!(w.r.releases(), [], "frame 2 can still use both");
    w.share(None);
    // On again before they are released: they do not come back.
    w.share(Some(NO_CAP));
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
    w.share(None);
    assert_eq!(w.settle("off").len(), 2);
    w.share(None);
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

/// The renderer's calls over [`FRAMES`], every path by `entry`, on a new
/// layer whose setting `set` makes, each frame's retirees released when it
/// completes; and the layer's counts after each.
fn calls_of(kept: u8, entry: Via, set: impl Fn(&mut World)) -> (Vec<Call>, Vec<(usize, u64)>) {
    let mut w = World::new();
    w.layer.set_levels_kept(kept);
    set(&mut w);
    let mut counts = Vec::new();
    for (norm, ids) in FRAMES {
        w.frame(norm, &via(entry, &ids));
        assert_eq!(w.layer.flats_shared(), 0, "{entry:?}");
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
/// It is what a layer as `Layer::new` makes it, sharing on, must do for a
/// caller whose witnesses `CheckedFlat::new` made.
///
/// Catches: any renderer call added where nothing is shared; an unmarked
/// witness of a path without a curve held as shared; a level change that
/// releases one by one in another order.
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
    let (log, counts) = calls_of(1, Via::Checked, |_| {});
    assert_eq!(log, want);
    let held: Vec<usize> = counts.iter().map(|c| c.0).collect();
    assert_eq!(held, [3, 4, 3, 4, 2]);
}

/// The same calls and counts, at levels kept 1 and 2, by any entry on a
/// layer set to `None` or set on and then off, and by the entries that
/// give no mark on one that is on with a cap of 0: nothing is counted,
/// held or removed that is not today.
///
/// Not seen here: the time of the level change with the setting off,
/// which must stay one `clear` of the counts (the review's P1); the
/// builder shows it by the diff.
///
/// Catches: the off path sharing a marked witness, or thinning a level's
/// flats; the cap compared with the sum of all flats.
#[test]
fn off_is_today() {
    for kept in [1, 2] {
        let today = calls_of(kept, Via::Checked, |_| {});
        for entry in [Via::Path, Via::Marked, Via::Checked, Via::Plain] {
            let none = calls_of(kept, entry, |w| w.share(None));
            assert_eq!(none, today, "kept {kept}, {entry:?}: None");
            let on_off = calls_of(kept, entry, |w| {
                w.share(Some(0));
                w.share(None);
            });
            assert_eq!(on_off, today, "kept {kept}, {entry:?}: on then off");
        }
        for entry in [Via::Checked, Via::Plain] {
            let unused = calls_of(kept, entry, |w| w.share(Some(0)));
            assert_eq!(unused, today, "kept {kept}, {entry:?}: on, unused");
        }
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
fn cap_acts_at_a_swap() {
    let mut w = World::on(NO_CAP, 2);
    let asks = [(0, Via::Path), (1, Via::Path), (CURVED, Via::Checked)];
    w.frame(1.5, &asks);
    w.frame(3.0, &asks);
    w.settle("two levels");
    w.share(Some(0));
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
fn cap_keeps_what_placed_misses_name() {
    let mut w = World::on(NO_CAP, 1);
    w.frame(1.5, &shared(&[0, 1, 2, 3]));
    let key_of_0 = 1;
    w.settle("level 2");
    w.share(Some(0));
    w.layer.begin_frame(3.0);
    w.layer
        .request_with(key_of_0, |_, _| -> Result<(Make, ()), Error> {
            panic!("a hit")
        })
        .expect("hits");
    w.layer
        .request_with(100, |_, flats| {
            by_path(flats, 1)?;
            Ok::<_, Error>((Make::Prepared(prepared(1, transform(3.0))), ()))
        })
        .expect("the request succeeds");
    w.layer
        .request_with(101, |_, flats| {
            let (r, fig) = by_path(flats, 3)?;
            by_path(flats, 2)?;
            by_path(flats, 5)?;
            let c = placed_at(&fig, 3.0);
            Ok::<_, Error>((Make::PlacedChecked(r, c), ()))
        })
        .expect("the request succeeds");
    w.layer
        .request_with(102, |_, flats| {
            let (r, fig) = by_path(flats, 6)?;
            let c = placed_at(&fig, 3.0);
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
fn thinned_bytes_leave_the_sum() {
    for short in [0, 1] {
        let mut w = World::on(0, 1);
        w.frame(1.5, &shared(&[0, 1, 2, 3, 4]));
        w.frame(3.0, &shared(&[1, 2]));
        w.settle("thinned");
        let left = w.r.sum(&id_set(&[1, 2]));
        w.share(Some(left - short));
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
// The models.

/// The flats a layer should hold, from design/017, 018, 027 and 032: maps
/// from path to handle for the current level, the kept one and the shared
/// flats, and the retirees with their tags. It has no bit table: a
/// request searches the maps themselves.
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

/// A frame's uploads as [`Model`] counts them: each path and whether it
/// will be shared, and each path's index.
#[derive(Default)]
struct Pending {
    list: Vec<(u64, bool)>,
    index: HashMap<u64, u32>,
}

impl Pending {
    /// Them with their handles, the first upload of the commit being
    /// `first`.
    fn uploaded(&self, first: u32) -> Vec<(u64, bool, FlatId)> {
        (first..)
            .zip(&self.list)
            .map(|(id, &(path, shared))| (path, shared, FlatId(id)))
            .collect()
    }
}

/// How often the seeded runs met what they are for.
#[derive(Debug, Default)]
struct Seen {
    thinned: usize,
    under_cap: usize,
    swaps: usize,
    kept_over_a_change: usize,
    both_ways: usize,
    other_level: usize,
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
    /// so far are `pending`, by whichever entry: the shared flat, else the
    /// level's, else the pending upload; a miss is pushed to those, shared
    /// when its witness is `marked` and the setting is on.
    fn request(&self, level: f64, path: u64, marked: bool, pending: &mut Pending) -> FlatRef {
        let of_level = if self.level == Some(level) {
            Some(&self.current)
        } else if self.kept_level == Some(level) {
            Some(&self.kept)
        } else {
            None
        };
        let of_level = of_level.and_then(|m| m.get(&path));
        if let Some(&id) = self.shared.get(&path).or(of_level) {
            return FlatRef::Held(id);
        }
        let i = *pending.index.entry(path).or_insert_with(|| {
            pending.list.push((path, marked && self.cap.is_some()));
            pending.list.len() as u32 - 1
        });
        FlatRef::Pending(i)
    }

    /// A successful commit of a frame at `level` (`None` without
    /// `begin_frame`).
    fn commit(
        &mut self,
        level: Option<f64>,
        uploaded: &[(u64, bool, FlatId)],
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
        for &(path, shared, id) in uploaded {
            let map = match shared {
                true => &mut self.shared,
                false => &mut self.current,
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

/// One request of a seeded frame: its key and its path's entry, and a
/// second path its closure asks for, by an entry of its own, and does not
/// place.
#[derive(Clone, Copy, Debug)]
struct Ask {
    key: u32,
    entry: Via,
    other: Option<(u64, Via)>,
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
    refused: usize,
}

/// Requests `asks` in a frame at `norm`, each path by the entry `entry`
/// makes of its own; a placement refused at the figures' level is prepared
/// by R19, as the demo's frame builder does.
fn build_seeded(w: &mut World, norm: f64, asks: &[Ask], entry: impl Fn(Via) -> Via) -> Built {
    let mut b = Built {
        level: w.layer.begin_frame(norm),
        ..Built::default()
    };
    let level = b.level;
    for &Ask {
        key,
        entry: own,
        other,
    } in asks
    {
        let path = PATHS[key as usize % PATHS.len()];
        let m = transform(NORMS[key as usize / PATHS.len()]);
        let want = w
            .layer
            .request_with(key, |_, flats| {
                let mut request = |path: u64, via: Via| -> Result<(FlatRef, FlatFigures), Error> {
                    let (r, fig) = ask(flats, path, via, &mut 0)?;
                    assert_eq!(fig, fresh(path, level), "path {path} by {via:?}");
                    b.given.push((path, via, r));
                    Ok((r, fig))
                };
                let (r, fig) = request(path, entry(own))?;
                if let Some((o, via)) = other {
                    request(o, entry(via))?;
                }
                Ok::<_, Error>(match place_figures(&fig, m, T) {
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
/// `forget_all`. Each request takes any of the entries, a path without a
/// curve also a marked witness made at another level.
///
/// After every operation the layer is as [`Model`] says, down to each ref
/// given and the flats the renderer holds, each request's figures are a
/// fresh flattening's at the frame's level, and each frame's level, counts
/// and rasters equal the twin's: what a frame shows does not
/// depend on the setting. [`Stub`] panics on a flat released twice or too
/// early.
///
/// Catches: every mutation named in this file but those of a panic.
#[test]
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
        other_level,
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
        other_level,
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
    let mut twin = World::off();
    let mut model = Model {
        levels_kept: 1,
        cap: Some(16_000_000),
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
                w.share(cap);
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
                        sharing: x.r.sharing,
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

/// An entry for a request of `path`, sharing `on` or off: any of the
/// four; for a path without a curve, with sharing on, at times a marked
/// witness made at another level, below or above the frame's.
fn entry_of(rng: &mut Rng, path: u64, on: bool) -> Via {
    match rng.below(8) {
        0 => Via::Checked,
        1 => Via::Plain,
        2 | 3 => Via::Marked,
        4 if on && path < CURVED => Via::MarkedAt([0.25, 3.0, 1024.0][rng.below(3) as usize]),
        _ => Via::Path,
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
        let path = PATHS[key as usize % PATHS.len()];
        let other = (rng.below(4) == 0).then(|| PATHS[rng.below(10) as usize]);
        asks.push(Ask {
            key: key as u32,
            entry: entry_of(rng, path, model.cap.is_some()),
            other: other.map(|o| (o, entry_of(rng, o, model.cap.is_some()))),
        });
    }
    let norm = NORMS[zoom as usize];
    let a = build_seeded(w, norm, &asks, |via| via);
    let b = build_seeded(twin, norm, &asks, |_| Via::Checked);
    assert_eq!(a.level, b.level, "{what}: the level");
    assert_eq!(a.refused, b.refused, "{what}: refusals");
    let mut pending = Pending::default();
    for &(path, via, r) in &a.given {
        let marked = via.marks() && path < CURVED;
        let want = model.request(a.level, path, marked, &mut pending);
        assert_eq!(r, want, "{what}: path {path} by {via:?}");
        seen.both_ways += usize::from(!marked && model.shared.contains_key(&path));
        seen.other_level += usize::from(
            matches!(via, Via::MarkedAt(l) if l != a.level) && matches!(r, FlatRef::Pending(_)),
        );
    }
    // The twin's uploads: its paths not held at the level.
    let twins = b
        .given
        .iter()
        .map(|g| match g.2 {
            FlatRef::Pending(i) => i as usize + 1,
            FlatRef::Held(_) => 0,
        })
        .max()
        .unwrap_or(0);

    match rng.below(12) {
        0 => {
            w.layer.abandon();
            twin.layer.abandon();
            return;
        }
        1 if !pending.list.is_empty() && twins > 0 => {
            w.r.fail_upload_in = Some(rng.below(pending.list.len() as u64) as usize);
            twin.r.fail_upload_in = Some(rng.below(twins as u64) as usize);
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
    assert_eq!(flats.uploaded, pending.list.len(), "{what}: uploads");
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
    let uploaded = pending.uploaded(first);
    model.commit(Some(a.level), &uploaded, &named, &w.r.bytes, seen);
    w.issue();
    twin.issue();
    model.issued += 1;
}

// ---------------------------------------------------------------------
// The bit table.

/// The path the bit-table runs give their `i`-th id, and whether it is
/// marked: one in five has a curve.
fn small_path(i: usize) -> (Path, bool) {
    let s = 2.0 + (i % 11) as f64;
    let mut p = Path::new();
    p.move_to(0.0, 0.0).line_to(s, 0.5);
    if i % 5 == 4 {
        p.quad_to(Point::new(s, s), Point::new(0.0, s));
    } else {
        p.line_to(0.0, s);
    }
    (p, i % 5 != 4)
}

/// A frame at `norm` that asks for the `which`-th of `ids` by
/// `request_path` and places each: every ref is [`Model`]'s, every
/// figure's level the frame's; then it is committed, its retirees are
/// released, and the layer holds what the model does.
fn play(w: &mut World, model: &mut Model, ids: &[u64], which: &[usize], norm: f64, what: &str) {
    let level = w.layer.begin_frame(norm);
    let mut pending = Pending::default();
    let mut refs = Vec::new();
    for &i in which {
        let (path, marked) = small_path(i);
        w.key += 1;
        w.layer
            .request_with(w.key, |_, flats| {
                let got: Result<(FlatRef, FlatFigures), Error> =
                    flats.request_path(ids[i], &path, FillRule::NonZero);
                let (r, fig) = got?;
                let want = model.request(level, ids[i], marked, &mut pending);
                assert_eq!(r, want, "{what}: the {i}th id, {:#x}", ids[i]);
                assert_eq!(fig.level, level, "{what}: the {i}th id");
                refs.push(r);
                let c = placed_at(&fig, norm);
                Ok::<_, Error>((Make::PlacedChecked(r, c), ()))
            })
            .expect("the request succeeds");
    }
    let first = w.r.next_flat;
    let (_, flats) = w.layer.commit_flat(&mut w.r).expect("commits");
    assert_eq!(flats.uploaded, pending.list.len(), "{what}: uploads");
    let named = refs
        .iter()
        .map(|r| match *r {
            FlatRef::Held(id) => id,
            FlatRef::Pending(i) => FlatId(first + i),
        })
        .collect();
    let mut seen = Seen::default();
    let uploaded = pending.uploaded(first);
    model.commit(Some(level), &uploaded, &named, &w.r.bytes, &mut seen);
    w.issue();
    model.issued += 1;
    w.settle(what);
    model.retired.clear();
    model.check(w, what);
}

/// Up to 2,000 paths (8,000 in a release build), one in five curved, by
/// `request_path`, against [`Model`], which has no bit table: the table
/// may order the searches and nothing else. The ids are dense from 0,
/// dense down from `u64::MAX`, multiples of 2^20 and of 2^44 (whose low
/// bits are all alike), and scattered. For each: the shared flats grow by
/// steps, each step's frame drawn twice, so that every path held is asked
/// for again after the table grew; a level is crossed; the cap thins them
/// to a third, and to none; the setting goes off and on; everything is
/// taken by `take_all_flats`, and forgotten by `forget_all`; after each,
/// every path is asked for again.
///
/// Catches: "the bit not set" for a new shared flat (it is uploaded a
/// second time); a table made anew when it grows, or after the cap, without
/// the flats that stay; one sized for the commit's uploads alone; an index
/// past its end for an id near `u64::MAX`; a set bit taken for a hit, or
/// for a reason not to search the level's map and the uploads, which some
/// curved path among so many meets by collision.
#[test]
fn the_bit_table_only_orders_searches() {
    let most = if cfg!(debug_assertions) { 2_000 } else { 8_000 };
    type IdOf = fn(u64) -> u64;
    let families: [(&str, IdOf); 5] = [
        ("dense", |i| i),
        ("dense from the top", |i| u64::MAX - i),
        ("multiples of 2^20", |i| i << 20),
        ("multiples of 2^44", |i| i << 44),
        ("scattered", |i| Rng(i << 7).next()),
    ];
    let all: Vec<usize> = (0..most).collect();
    let third: Vec<usize> = (0..most).step_by(3).collect();
    let curved: Vec<usize> = (0..most).filter(|&i| !small_path(i).1).collect();
    for (name, id_of) in families {
        let ids: Vec<u64> = (0..most as u64).map(id_of).collect();
        let distinct: BTreeSet<u64> = ids.iter().copied().collect();
        assert_eq!(distinct.len(), most, "{name}");
        let mut w = World::on(NO_CAP, 1);
        let mut model = Model {
            levels_kept: 1,
            cap: Some(NO_CAP),
            ..Model::default()
        };
        let go = |w: &mut World, model: &mut Model, which: &[usize], norm: f64, step: &str| {
            for again in ["", ", again"] {
                let what = format!("{name}, {step}{again}, {} paths", which.len());
                play(w, model, &ids, which, norm, &what);
            }
        };
        for n in [1, 2, 7, 60, 500, most] {
            go(&mut w, &mut model, &all[..n], 1.5, "growth");
        }
        go(&mut w, &mut model, &all, 3.0, "a level crossed");

        w.share(Some(0));
        model.cap = Some(0);
        go(&mut w, &mut model, &third, 12.0, "thinned to a third");
        assert!(w.layer.flats_shared() < most / 3, "{name}: not thinned");
        go(&mut w, &mut model, &all, 12.0, "after the thinning");
        go(&mut w, &mut model, &curved, 1.5, "thinned to none");
        assert_eq!(w.layer.flats_shared(), 0, "{name}");
        go(&mut w, &mut model, &all, 1.5, "from none");

        w.share(None);
        let gone = std::mem::take(&mut model.shared);
        model.retire(gone.into_values());
        model.cap = None;
        go(&mut w, &mut model, &third, 1.5, "off");
        w.share(Some(NO_CAP));
        model.cap = Some(NO_CAP);
        go(&mut w, &mut model, &all, 1.5, "on again");
        go(&mut w, &mut model, &all, 3.0, "on again, a level crossed");

        for id in w.layer.take_all_flats() {
            w.r.release_flat(id).expect("held by the stub");
        }
        let empty = |model: &Model| Model {
            levels_kept: 1,
            cap: Some(NO_CAP),
            issued: model.issued,
            ..Model::default()
        };
        model = empty(&model);
        go(&mut w, &mut model, &all[..60], 3.0, "after a clear");
        go(&mut w, &mut model, &all, 3.0, "after a clear");

        w.layer.forget_all();
        w.r = Stub {
            issued: w.r.issued,
            completed: w.r.completed,
            sharing: true,
            ..Stub::default()
        };
        model = empty(&model);
        go(&mut w, &mut model, &all[..7], 1.5, "after forget_all");
        go(&mut w, &mut model, &all, 1.5, "after forget_all");
    }
}
