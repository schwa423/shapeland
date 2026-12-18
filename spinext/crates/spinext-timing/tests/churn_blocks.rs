// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the `churn` units' names (design/014, step tl0), every host,
//! no GPU: `churn` selects Glyph's and Line's units, each unit name
//! selects itself, and neither is in the default set. The frames' own
//! tests are the unit tests of `workloads::churn` (macOS, on `cpu`).
//!
//! Mutation, run and restored: `--blocks churn` extending the bench
//! units: caught by `churn_names_and_group`.

use spinext_timing::run::parse_run_args;
use spinext_timing::workloads::{CHURN_FRAMES, CHURN_UNITS, Unit, churn_block};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn churn_names_and_group() {
    let a = parse_run_args(&args(&["--out", "d", "--blocks", "churn"])).unwrap();
    assert_eq!(a.units, CHURN_UNITS);
    let names: Vec<String> = CHURN_UNITS.iter().map(|u| u.name()).collect();
    assert_eq!(names, ["churn:glyph", "churn:line"]);
    for u in &CHURN_UNITS {
        let a = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
        assert_eq!(a.units, [*u]);
    }
    let default = parse_run_args(&args(&["--out", "d"])).unwrap();
    assert!(
        default.units.iter().all(|u| !matches!(u, Unit::Churn(_))),
        "the default set holds a churn unit"
    );
    assert!(churn_block("glyph").starts_with("churn/glyph/"));
    assert_eq!(CHURN_FRAMES, 241);
}
