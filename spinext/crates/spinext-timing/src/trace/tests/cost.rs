// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-cost` (design/021 section 6).

use crate::trace::cost::{Cost, lines, measure};

/// Both figures are finite and positive, and a recorded slice is under
/// 1 µs (a loose bound: a loaded machine must not fail it); a second
/// session can start after.
#[test]
#[ignore = "t1b"]
fn the_costs_are_measured() {
    let _lock = spinext_trace::test_lock();
    let c = measure().unwrap();
    assert!(c.slice_ns.is_finite() && c.slice_ns > 0.0, "{c:?}");
    assert!(c.site_ns.is_finite() && c.site_ns > 0.0, "{c:?}");
    // Not in a debug build: its code is not the harness's.
    #[cfg(not(debug_assertions))]
    assert!(c.slice_ns < 1_000.0, "{c:?}");
    assert!(spinext_trace::Session::start(1).is_ok());
}

/// Two lines, a figure each.
#[test]
#[ignore = "t1b"]
fn the_lines_name_both_figures() {
    let c = Cost {
        slice_ns: 61.504,
        site_ns: 0.75,
    };
    assert_eq!(
        lines(&c),
        ["recorded slice: 61.50 ns", "site not recording: 0.75 ns"]
    );
}
