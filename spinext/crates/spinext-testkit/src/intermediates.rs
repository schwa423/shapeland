// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shared by the tests of `Intermediates::bytes` on `cpu`, `simd` and
//! `metal` (design/015, step rl0-t): the canonical size computed from a
//! raster value, the fills of the multi-app Glyph scene and of the
//! corpus, and a check that runs a renderer over a list of fills and
//! tallies how its `bytes` compares with the size computed here.
//!
//! The size is design/015's ("The calls", `RasterBytes`): 16 bytes per
//! entry (a nonzero pixel of the value), 4 per row start with rows + 1
//! row starts, where rows is the span from the first row holding an
//! entry to the last (0 for an empty raster), and 32 for the header. It
//! is computed here from the value alone, not with `RasterBytes::size`.

use std::fmt;

use spinext_core::{Intermediates, PreparedFill, RasterValue};

use crate::conformance::corpus_required;
use crate::corpus;
use crate::goldens::pinned_multiapp_config;
use crate::multiapp::{Granularity, MultiApp};
use crate::scene::from_corpus;

/// The entries of `value` and its row starts (rows + 1).
pub fn entries_and_row_starts(value: &RasterValue) -> (u64, u64) {
    let entries = value.iter().count() as u64;
    let mut first: Option<i32> = None;
    let mut last: Option<i32> = None;
    for (_, j, _, _) in value.iter() {
        first = Some(first.map_or(j, |f| f.min(j)));
        last = Some(last.map_or(j, |l| l.max(j)));
    }
    let rows = match (first, last) {
        (Some(f), Some(l)) => (i64::from(l) - i64::from(f) + 1) as u64,
        _ => 0,
    };
    (entries, rows + 1)
}

/// The canonical size of a raster whose value is `value`.
pub fn formula_bytes(value: &RasterValue) -> u64 {
    let (entries, row_starts) = entries_and_row_starts(value);
    entries * 16 + row_starts * 4 + 32
}

/// The rows of `fill`'s own row bound: from the row of its smallest
/// end point y to the row of its largest, the largest taken as
/// exclusive (`tight`, a segment ending on a row's top edge does not
/// reach that row) or inclusive (`loose`). Both 0 for a fill with no
/// segment.
pub fn fill_row_bounds(fill: &PreparedFill) -> (u64, u64) {
    let s = spinext_core::limits::SUBPIXELS_PER_PIXEL;
    let ys = fill.segments.iter().flat_map(|g| [g.y0, g.y1]);
    let (Some(lo), Some(hi)) = (ys.clone().min(), ys.max()) else {
        return (0, 0);
    };
    let first = i64::from(lo.div_euclid(s));
    let tight = (i64::from((hi - 1).div_euclid(s)) - first + 1).max(0) as u64;
    let loose = (i64::from(hi.div_euclid(s)) - first + 1) as u64;
    (tight, loose)
}

/// The prepared fills of the multi-app Glyph scene (the pinned
/// configuration), in fill id order.
pub fn glyph_fills() -> Vec<PreparedFill> {
    let mut app = MultiApp::new(pinned_multiapp_config(Granularity::Glyph))
        .expect("synthetic glyphs need no font");
    let (desc, _) = app.scene();
    desc.fills
        .values()
        .map(|f| spinext_core::prepare(f).expect("a Glyph fill prepares"))
        .collect()
}

/// The corpus's fills, one list per manifest entry that loads, each fill
/// prepared (fills that fail to prepare are left out); `None`, with a
/// printed note, when the corpus is absent and not required.
///
/// # Panics
///
/// If the corpus is absent and `SPINEXT_REQUIRE_CORPUS` is set.
pub fn corpus_fills() -> Option<Vec<(String, Vec<PreparedFill>)>> {
    let dir = corpus::corpus_tests_dir();
    if !dir.is_dir() {
        assert!(
            !corpus_required(),
            "the corpus is required and absent at {}",
            dir.display()
        );
        eprintln!("SKIPPED: bytes over the corpus: resvg corpus absent");
        return None;
    }
    let manifest = std::fs::read_to_string(corpus::manifest_path()).expect("the corpus manifest");
    let mut out = Vec::new();
    for rel in corpus::manifest_entries(&manifest) {
        let Ok(scene) = corpus::load_svg(&dir.join(rel)) else {
            continue;
        };
        let fills: Vec<PreparedFill> = from_corpus(&scene)
            .fills
            .values()
            .filter_map(|f| spinext_core::prepare(f).ok())
            .collect();
        if !fills.is_empty() {
            out.push((rel.to_string(), fills));
        }
    }
    assert!(!out.is_empty(), "the corpus gave no fills");
    Some(out)
}

/// How a renderer's `bytes` compared with [`formula_bytes`] over a set
/// of rasters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BytesTally {
    /// Rasters checked.
    pub rasters: usize,
    /// Of them, empty ones (no entry).
    pub empty: usize,
    /// Rasters whose `bytes` was not marked exact.
    pub not_exact: usize,
    /// Rasters whose `bytes` differs from the formula.
    pub differ: usize,
    /// Of those, rasters whose `bytes` is below the formula.
    pub below: usize,
    /// Of those, rasters whose excess over the formula is not a whole
    /// number of row starts (4 bytes), so not the row term alone.
    pub not_rows: usize,
    /// The largest excess of `bytes` over the formula.
    pub max_over: u64,
    /// The sum of the excesses of `bytes` over the formula.
    pub total_over: u64,
    /// Rasters whose excess over the formula is wholly row starts and
    /// whose row starts so implied (`bytes` less 16 per entry of the
    /// value and the header, over 4) lie between the formula's and one
    /// more than the fill's loose row bound ([`fill_row_bounds`]): the
    /// entry term is the value's and the row term within the fill's rows.
    pub rows_within_bound: usize,
    /// Of the rasters that differ, those whose implied row starts are
    /// exactly the fill's tight row bound + 1.
    pub differ_tight: usize,
    /// Of the rasters that differ, those whose implied row starts are
    /// exactly the fill's loose row bound + 1.
    pub differ_loose: usize,
    /// The first few differences, for the failure message.
    pub examples: Vec<String>,
}

impl BytesTally {
    /// Adds the comparison of `got` (a `bytes` result) with `value`.
    pub fn add(
        &mut self,
        what: &str,
        got: spinext_core::RasterBytes,
        value: &RasterValue,
        fill: &PreparedFill,
    ) {
        let want = formula_bytes(value);
        let (e, s) = entries_and_row_starts(value);
        let (tight, loose) = fill_row_bounds(fill);
        let rest = got.bytes.checked_sub(16 * e + 32);
        let implied = rest.filter(|r| r.is_multiple_of(4)).map(|r| r / 4);
        if implied.is_some_and(|r| s <= r && r <= loose + 1) {
            self.rows_within_bound += 1;
        }
        self.rasters += 1;
        if value.is_empty() {
            self.empty += 1;
        }
        if !got.exact {
            self.not_exact += 1;
        }
        if got.bytes != want {
            self.differ += 1;
            if got.bytes < want {
                self.below += 1;
            } else {
                let over = got.bytes - want;
                self.max_over = self.max_over.max(over);
                self.total_over += over;
                if !over.is_multiple_of(4) {
                    self.not_rows += 1;
                }
            }
            if implied == Some(tight + 1) {
                self.differ_tight += 1;
            }
            if implied == Some(loose + 1) {
                self.differ_loose += 1;
            }
            if self.examples.len() < 5 {
                self.examples.push(format!(
                    "{what}: bytes {} (exact {}), formula {want} ({e} entries, {s} row starts), \
                     the fill's row bound {tight} rows (tight) or {loose} (loose)",
                    got.bytes, got.exact
                ));
            }
        }
    }

    /// Adds every count of `other`.
    pub fn merge(&mut self, other: &BytesTally) {
        self.rasters += other.rasters;
        self.empty += other.empty;
        self.not_exact += other.not_exact;
        self.differ += other.differ;
        self.below += other.below;
        self.not_rows += other.not_rows;
        self.max_over = self.max_over.max(other.max_over);
        self.total_over += other.total_over;
        self.rows_within_bound += other.rows_within_bound;
        self.differ_tight += other.differ_tight;
        self.differ_loose += other.differ_loose;
        for e in &other.examples {
            if self.examples.len() < 5 {
                self.examples.push(e.clone());
            }
        }
    }
}

impl fmt::Display for BytesTally {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} rasters ({} empty): {} not exact, {} differ from the formula ({} below, {} not \
             a whole number of row starts), excess at most {} and {} in total; {} with the \
             entry term the value's and the row starts within the fill's row bound; of those \
             that differ, {} at the tight row bound + 1, {} at the loose",
            self.rasters,
            self.empty,
            self.not_exact,
            self.differ,
            self.below,
            self.not_rows,
            self.max_over,
            self.total_over,
            self.rows_within_bound,
            self.differ_tight,
            self.differ_loose
        )?;
        for e in &self.examples {
            write!(f, "\n  {e}")?;
        }
        Ok(())
    }
}

/// Rasterizes `fills` on `r` in one `rasterize_all`, reads each raster's
/// value, then its `bytes`, tallies the comparison, and releases the
/// rasters.
pub fn tally_fills<R: Intermediates + ?Sized>(
    what: &str,
    r: &mut R,
    fills: &[PreparedFill],
) -> BytesTally {
    let ids = r
        .rasterize_all(fills)
        .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
    let mut tally = BytesTally::default();
    for (k, &id) in ids.iter().enumerate() {
        let value = r
            .raster_value(id)
            .unwrap_or_else(|e| panic!("{what}: raster_value of fill {k}: {e}"));
        let got = r
            .bytes(id)
            .unwrap_or_else(|e| panic!("{what}: bytes of fill {k}: {e}"));
        tally.add(&format!("{what}, fill {k}"), got, &value, &fills[k]);
    }
    for id in ids {
        r.release(id)
            .unwrap_or_else(|e| panic!("{what}: release: {e}"));
    }
    tally
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formula_by_hand() {
        let empty = RasterValue::new();
        assert_eq!(entries_and_row_starts(&empty), (0, 1));
        assert_eq!(formula_bytes(&empty), 36);
        // Three entries on rows 2 and 5: rows 2 to 5 are 4 rows, 5 starts.
        let v: RasterValue = [(0, 2, 1, 1), (7, 2, -1, 0), (3, 5, 0, 4)]
            .into_iter()
            .collect();
        assert_eq!(entries_and_row_starts(&v), (3, 5));
        assert_eq!(formula_bytes(&v), 3 * 16 + 5 * 4 + 32);
        // One entry at a negative row.
        let one: RasterValue = [(-4, -9, 2, 0)].into_iter().collect();
        assert_eq!(formula_bytes(&one), 16 + 2 * 4 + 32);
    }

    #[test]
    fn row_bounds_by_hand() {
        use spinext_core::{FillRule, Segment};
        let f = |segments: Vec<Segment>| PreparedFill {
            segments,
            rule: FillRule::NonZero,
        };
        assert_eq!(fill_row_bounds(&f(Vec::new())), (0, 0));
        // y from 1 px to 3 px exactly: rows 1 and 2, or 1 to 3.
        let edge = f(vec![Segment::new(0, 32, 5, 96), Segment::new(5, 96, 0, 32)]);
        assert_eq!(fill_row_bounds(&edge), (2, 3));
        // y from -0.5 px to 2.5 px: rows -1 to 2 either way.
        let mid = f(vec![Segment::new(0, -16, 0, 80)]);
        assert_eq!(fill_row_bounds(&mid), (4, 4));
    }
}
