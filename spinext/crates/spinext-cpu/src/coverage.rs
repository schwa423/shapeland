// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Coverage (SPEC section 5): from a raster value to a coverage byte per
//! pixel.

use spinext_core::{FillRule, RasterValue};

/// R32, R33: the coverage 0..=255 of a pixel with accumulated value `v`
/// under `rule`.
pub(crate) fn coverage(v: i64, rule: FillRule) -> u8 {
    let v = match rule {
        // R32: v = min(|V|, 2048).
        FillRule::NonZero => v.unsigned_abs().min(2048),
        // R33: v = |V| mod 4096; if v > 2048 then v = 4096 − v.
        FillRule::EvenOdd => {
            let m = v.unsigned_abs() % 4096;
            if m > 2048 { 4096 - m } else { m }
        }
    };
    // R32, R33: ⌊(255·v + 1024) / 2048⌋; v ≤ 2048, so the result ≤ 255.
    ((255 * v + 1024) / 2048) as u8
}

/// A nonzero entry of a raster row: column `i` and its cover and area
/// (R29).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) i: i32,
    pub(crate) cover: i64,
    pub(crate) area: i64,
}

/// The nonzero entries of one raster row, ascending i.
pub(crate) type Row = Vec<Entry>;

/// R31: the accumulated values V of one raster row over the pixel columns
/// `i0..i1`, written into `out`, which is cleared first so that one buffer
/// serves every row. `row` holds that row's nonzero entries in ascending
/// i, including entries left of `i0`, whose covers count toward every V to
/// their right.
pub(crate) fn row_values_into(row: &[Entry], i0: i32, i1: i32, out: &mut Vec<i64>) {
    out.clear();
    let mut next = 0;
    // Σ cover(i', j) over entries with i' < i.
    let mut left = 0i64;
    for i in i0..i1 {
        while next < row.len() && row[next].i < i {
            left += row[next].cover;
            next += 1;
        }
        let v = match row.get(next) {
            // R31: V(i, j) = 64·Σ_{i' ≤ i} cover(i', j) − area(i, j).
            Some(e) if e.i == i => 64 * (left + e.cover) - e.area,
            _ => 64 * left,
        };
        out.push(v);
    }
}

/// [`row_values_into`] into a new vector.
#[cfg(test)]
pub(crate) fn row_values(row: &[Entry], i0: i32, i1: i32) -> Vec<i64> {
    let mut out = Vec::new();
    row_values_into(row, i0, i1, &mut out);
    out
}

/// The rows of a raster value: for each row j with a nonzero entry, in
/// ascending j, its entries in ascending i. `RasterValue::iter` is
/// row-major, so each row arrives already sorted. A raster's rows are
/// built once, when it is rasterized.
pub(crate) fn rows(value: &RasterValue) -> Vec<(i32, Row)> {
    let mut rows: Vec<(i32, Row)> = Vec::new();
    for (i, j, cover, area) in value.iter() {
        let e = Entry { i, cover, area };
        match rows.last_mut() {
            Some((row, entries)) if *row == j => entries.push(e),
            _ => rows.push((j, vec![e])),
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r32_r33_examples() {
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            assert_eq!(coverage(-2048, rule), 255);
            assert_eq!(coverage(2048, rule), 255);
            assert_eq!(coverage(-1024, rule), 128);
            assert_eq!(coverage(-672, rule), 84);
            assert_eq!(coverage(0, rule), 0);
        }
        assert_eq!(coverage(-3072, FillRule::NonZero), 255);
        assert_eq!(coverage(-3072, FillRule::EvenOdd), 128);
        assert_eq!(coverage(-4096, FillRule::EvenOdd), 0);
        assert_eq!(coverage(6144, FillRule::EvenOdd), 255);
        assert_eq!(coverage(1 << 31, FillRule::NonZero), 255);
    }

    #[test]
    fn r32_rounds_to_nearest_ties_up() {
        for v in 0..=2048i64 {
            let c = i64::from(coverage(v, FillRule::NonZero));
            // |255·v/2048 − c| ≤ 1/2, a tie going up.
            let diff = 2 * 255 * v - 2 * 2048 * c;
            assert!((-2048..2048).contains(&diff), "v = {v}");
            assert_eq!(coverage(-v, FillRule::NonZero), c as u8);
            assert_eq!(coverage(v, FillRule::EvenOdd), c as u8);
            assert_eq!(coverage(4096 - v, FillRule::EvenOdd), c as u8);
            assert_eq!(coverage(4096 + v, FillRule::EvenOdd), c as u8);
        }
    }

    /// Example 9.2's raster value.
    fn example_9_2() -> RasterValue {
        [
            (0, 0, -18, -480),
            (1, 0, 12, 384),
            (2, 0, 6, 90),
            (0, 1, -26, -832),
            (2, 1, 7, 329),
            (3, 1, 12, 384),
            (4, 1, 7, 133),
        ]
        .into_iter()
        .collect()
    }

    #[test]
    fn r31_example_9_2() {
        let rows = rows(&example_9_2());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, 0);
        assert_eq!(rows[1].0, 1);
        let v0 = row_values(&rows[0].1, 0, 6);
        assert_eq!(v0, vec![-672, -768, -90, 0, 0, 0]);
        let v1 = row_values(&rows[1].1, 0, 6);
        assert_eq!(v1, vec![-832, -1664, -1545, -832, -133, 0]);
        let c0: Vec<u8> = v0.iter().map(|&v| coverage(v, FillRule::NonZero)).collect();
        assert_eq!(c0, vec![84, 96, 11, 0, 0, 0]);
        let c1: Vec<u8> = v1.iter().map(|&v| coverage(v, FillRule::NonZero)).collect();
        assert_eq!(c1, vec![104, 207, 192, 104, 17, 0]);
    }

    #[test]
    fn r31_entries_left_of_the_range_count() {
        let rows = rows(&example_9_2());
        // Starting at column 2 still includes the covers of columns 0, 1.
        assert_eq!(row_values(&rows[1].1, 2, 4), vec![-1545, -832]);
        // Columns left of every entry have V = 0.
        assert_eq!(row_values(&rows[1].1, -3, 0), vec![0, 0, 0]);
        // An empty range.
        assert!(row_values(&rows[1].1, 4, 4).is_empty());
    }

    #[test]
    fn r31_r32_r33_example_9_3() {
        let value: RasterValue = [
            (2, 0, 32, 0),
            (0, 0, -32, 0),
            (3, 0, 32, 1024),
            (1, 0, -32, -1024),
        ]
        .into_iter()
        .collect();
        let rows = rows(&value);
        let v = row_values(&rows[0].1, 0, 5);
        assert_eq!(v, vec![-2048, -3072, -2048, -1024, 0]);
        let nz: Vec<u8> = v.iter().map(|&v| coverage(v, FillRule::NonZero)).collect();
        assert_eq!(nz, vec![255, 255, 255, 128, 0]);
        let eo: Vec<u8> = v.iter().map(|&v| coverage(v, FillRule::EvenOdd)).collect();
        assert_eq!(eo, vec![255, 128, 255, 128, 0]);
    }

    #[test]
    fn r31_example_9_1() {
        let value: RasterValue = [(1, 1, -32, 0), (3, 1, 32, 0)].into_iter().collect();
        let rows = rows(&value);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, 1);
        assert_eq!(row_values(&rows[0].1, 0, 5), vec![0, -2048, -2048, 0, 0]);
    }
}
