// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The exact-area oracle through its public API, on cases its own unit
//! tests do not reach.

use num_bigint::BigInt;
use num_rational::BigRational;
use spinext_testkit::exact_area::{FillRule, exact_area};

/// A bow tie on a 1 × 1 surface whose two edges cross at (1/2, 1/2),
/// strictly inside the row, so the oracle must cut the band at the
/// crossing. Each triangle covers 1/4 with winding of opposite sign, so
/// the area is 1/2 under both rules.
#[test]
fn bow_tie_crossing_inside_a_row() {
    let tie = [(0.0, 0.0), (1.0, 1.0), (1.0, 0.0), (0.0, 1.0)];
    let half = BigRational::new(BigInt::from(1), BigInt::from(2));
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        let c = exact_area(&[&tie[..]], rule, 1, 1).expect("valid polygon");
        assert_eq!(c.exact(0, 0), &half, "{rule:?}");
    }
}
