// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/019 section 8 (step f0): the two units of their own groups,
//! pure parts, every host:
//!
//! - `flush_apart_unit`: `Unit::FlushApart("tiger-2048x2048")`, named
//!   `flush-apart:tiger-2048x2048`, the one unit of `FLUSH_APART_UNITS`;
//!   `--blocks flush-apart` and its name select exactly it.
//! - `bench_paced_unit`: `Unit::BenchPaced("paris-1280x800")`, named
//!   `bench-paced:paris-1280x800`, the one unit of `BENCH_PACED_UNITS`;
//!   `--blocks bench-paced` and its name select exactly it.
//! - `neither_unit_is_in_a_default_set`: neither unit is in the default
//!   set, in `PACED_UNITS`, or selected by `--blocks paced`, `bench` or
//!   `bench-second`.
//!
//! Ignored `f0` until the builder names the units.

use spinext_timing::run::parse_run_args;
use spinext_timing::workloads::bench::BENCH_UNITS;
use spinext_timing::workloads::{
    BENCH_PACED_UNITS, BENCH_SECOND_UNITS, FLUSH_APART_UNITS, PACED_UNITS, Unit,
};

fn units(args: &[&str]) -> Vec<Unit> {
    parse_run_args(&args.iter().map(|v| v.to_string()).collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{args:?}: {e}"))
        .units
}

/// The `flush-apart` unit, its name and its group.
#[test]
#[ignore = "f0"]
fn flush_apart_unit() {
    let u = Unit::FlushApart("tiger-2048x2048");
    assert_eq!(FLUSH_APART_UNITS, [u]);
    assert_eq!(u.name(), "flush-apart:tiger-2048x2048");
    assert_eq!(units(&["--out", "d", "--blocks", "flush-apart"]), vec![u]);
    assert_eq!(
        units(&["--out", "d", "--blocks", "flush-apart:tiger-2048x2048"]),
        vec![u]
    );
}

/// The `bench-paced` unit, its name and its group.
#[test]
#[ignore = "f0"]
fn bench_paced_unit() {
    let u = Unit::BenchPaced("paris-1280x800");
    assert_eq!(BENCH_PACED_UNITS, [u]);
    assert_eq!(u.name(), "bench-paced:paris-1280x800");
    assert_eq!(units(&["--out", "d", "--blocks", "bench-paced"]), vec![u]);
    assert_eq!(
        units(&["--out", "d", "--blocks", "bench-paced:paris-1280x800"]),
        vec![u]
    );
}

/// Neither unit in a default set or in another group.
#[test]
#[ignore = "f0"]
fn neither_unit_is_in_a_default_set() {
    let ours = [FLUSH_APART_UNITS[0], BENCH_PACED_UNITS[0]];
    for u in ours {
        let n = u.name();
        assert!(!PACED_UNITS.contains(&u), "{n} in PACED_UNITS");
        assert!(!BENCH_UNITS.contains(&u), "{n} in BENCH_UNITS");
        assert!(
            !BENCH_SECOND_UNITS.contains(&u),
            "{n} in BENCH_SECOND_UNITS"
        );
        assert!(
            !units(&["--out", "d"]).contains(&u),
            "{n} in the default set"
        );
        for group in ["paced", "bench", "bench-second"] {
            assert!(
                !units(&["--out", "d", "--blocks", group]).contains(&u),
                "{n} selected by --blocks {group}"
            );
        }
    }
    assert_eq!(
        units(&["--out", "d", "--blocks", "flush-apart,bench-paced"]),
        ours.to_vec()
    );
}
