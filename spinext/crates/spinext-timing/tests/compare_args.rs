// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `compare::order` and `compare::parse_compare_args` from the
//! module's documented usage (design/009, "Measurement method", A/B).
//! Every host. Parsing writes nothing; `--name` and a bare `--export`
//! resolve against the checkout found from the current directory, which
//! for a test is the crate's directory, inside the checkout.
//!
//! The crate's doc tests already cover `order(4)` and one `--runs 3`
//! refusal.
//!
//! Mutation, run and restored: `order` giving A B A B: caught by
//! `order_a_b_b_a`.

use std::path::PathBuf;
use std::time::Duration;

use spinext_timing::compare::{
    CHILD_TIMEOUT_S, CompareCmd, DATA_DIR, DEFAULT_RUNS, MAX_RUNS, REPORTS_DIR, Side,
    checkout_root, order, parse_compare_args,
};

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn parse(v: &[&str]) -> Result<CompareCmd, String> {
    parse_compare_args(&args(v))
}

fn run_of(v: &[&str]) -> spinext_timing::compare::CompareArgs {
    match parse(v) {
        Ok(CompareCmd::Run(c)) => c,
        other => panic!("{v:?}: {other:?}"),
    }
}

fn refused(v: &[&str]) {
    assert!(parse(v).is_err(), "{v:?} accepted: {:?}", parse(v));
}

/// A B B A repeated, `runs` of each for an even count; an odd count ends
/// after the first two of a group (A B), as the docs say.
#[test]
fn order_a_b_b_a() {
    use Side::{A, B};
    assert_eq!(order(2), [A, B, B, A]);
    assert_eq!(order(6), [A, B, B, A, A, B, B, A, A, B, B, A]);
    for n in [2usize, 4, 16, 20] {
        let o = order(n);
        assert_eq!(o.len(), 2 * n);
        assert_eq!(o.iter().filter(|&&s| s == A).count(), n);
        for (k, s) in o.iter().enumerate() {
            let want = if matches!(k % 4, 0 | 3) { A } else { B };
            assert_eq!(*s, want, "order({n})[{k}]");
        }
    }
    assert_eq!(order(1), [A, B]);
    assert_eq!(order(3), [A, B, B, A, A, B]);
    assert!(order(0).is_empty());
}

/// Two binaries and `--out`: the defaults (20 runs, a 300 s timeout, no
/// options), the binaries in order.
#[test]
fn defaults() {
    let c = run_of(&["bin-a", "bin-b", "--out", "d"]);
    assert_eq!(c.a, PathBuf::from("bin-a"));
    assert_eq!(c.b, PathBuf::from("bin-b"));
    assert_eq!(c.out, PathBuf::from("d"));
    assert_eq!(c.runs, DEFAULT_RUNS);
    assert_eq!(DEFAULT_RUNS, 20);
    assert_eq!(c.timeout, Duration::from_secs(CHILD_TIMEOUT_S));
    assert!(c.run_args.is_empty() && c.b_args.is_empty());
}

/// `--runs`: even, 2 to `MAX_RUNS`; odd, 0, too many and not a number
/// refused.
#[test]
fn runs_even_within_bounds() {
    let base = ["a", "b", "--out", "d", "--runs"];
    for n in [2usize, 16, MAX_RUNS] {
        let s = n.to_string();
        let mut v = base.to_vec();
        v.push(&s);
        assert_eq!(run_of(&v).runs, n);
    }
    for bad in ["0", "1", "3", "17", "-2", "x", ""] {
        let mut v = base.to_vec();
        v.push(bad);
        refused(&v);
    }
    let over = (MAX_RUNS + 2).to_string();
    let mut v = base.to_vec();
    v.push(&over);
    refused(&v);
    refused(&base);
}

/// `--timeout-s`: 1 to 3600.
#[test]
fn timeout_bounds() {
    let c = run_of(&["a", "b", "--out", "d", "--timeout-s", "3600"]);
    assert_eq!(c.timeout, Duration::from_secs(3600));
    let c = run_of(&["a", "b", "--out", "d", "--timeout-s", "1"]);
    assert_eq!(c.timeout, Duration::from_secs(1));
    for bad in ["0", "3601", "x"] {
        refused(&["a", "b", "--out", "d", "--timeout-s", bad]);
    }
}

/// `--b-arg`: one argument each, in order, for B only; checked by `run`'s
/// parser with the shared options before anything runs. `run`'s options
/// go to both builds. Unknown options and bad values are refused.
#[test]
fn b_args_and_run_options() {
    let c = run_of(&[
        "a",
        "b",
        "--out",
        "d",
        "--blocks",
        "b2b:glyph",
        "--b-arg",
        "--busy-loop",
        "--b-arg",
        "0.05",
        "--profile",
        "v2",
    ]);
    assert_eq!(
        c.run_args,
        args(&["--blocks", "b2b:glyph", "--profile", "v2"])
    );
    assert_eq!(c.b_args, args(&["--busy-loop", "0.05"]));
    // B's option checked: the busy loop takes at most 0.5.
    refused(&[
        "a",
        "b",
        "--out",
        "d",
        "--b-arg",
        "--busy-loop",
        "--b-arg",
        "0.9",
    ]);
    // B's option without its value.
    refused(&["a", "b", "--out", "d", "--b-arg", "--busy-loop"]);
    // `--out` is the comparison's, not a run option, for either build.
    refused(&["a", "b", "--out", "d", "--b-arg", "--out", "--b-arg", "x"]);
    // Unknown options, and a run option with a bad value.
    refused(&["a", "b", "--out", "d", "--no-such-option", "1"]);
    refused(&[
        "a",
        "b",
        "--out",
        "d",
        "--b-arg",
        "--no-such-option",
        "--b-arg",
        "1",
    ]);
    refused(&["a", "b", "--out", "d", "--profile", "v9"]);
    refused(&["a", "b", "--out", "d", "--blocks", "no-such-unit"]);
    // Not two binaries.
    refused(&["a", "--out", "d"]);
    refused(&["a", "b", "c", "--out", "d"]);
}

/// `--out` or `--name` is required; `--out` wins; `--name NAME` is
/// `target/timing-data/NAME` under the checkout's root and must be a
/// plain name.
#[test]
fn out_and_name() {
    refused(&["a", "b"]);
    let c = run_of(&["a", "b", "--name", "n1", "--out", "d"]);
    assert_eq!(c.out, PathBuf::from("d"));
    let root = checkout_root(&std::env::current_dir().unwrap()).expect("inside the checkout");
    let c = run_of(&["a", "b", "--name", "n1"]);
    assert_eq!(c.out, root.join(DATA_DIR).join("n1"));
    for bad in ["", "x/y", ".hidden", ".."] {
        refused(&["a", "b", "--name", bad]);
    }
}

/// `--summarize DIR` alone; `--export DIR [--to DEST]`, `DEST` by default
/// `spinext/reports/data/NAME` under the checkout's root; either refused
/// with anything else or anywhere but first.
#[test]
fn summarize_and_export() {
    assert_eq!(
        parse(&["--summarize", "x/cmp"]),
        Ok(CompareCmd::Summarize(PathBuf::from("x/cmp")))
    );
    refused(&["--summarize"]);
    refused(&["--summarize", "x", "y"]);
    refused(&["a", "b", "--out", "d", "--summarize", "x"]);
    assert_eq!(
        parse(&["--export", "x/cmp", "--to", "elsewhere"]),
        Ok(CompareCmd::Export {
            dir: PathBuf::from("x/cmp"),
            dest: PathBuf::from("elsewhere"),
        })
    );
    let root = checkout_root(&std::env::current_dir().unwrap()).expect("inside the checkout");
    assert_eq!(
        parse(&["--export", "x/cmp"]),
        Ok(CompareCmd::Export {
            dir: PathBuf::from("x/cmp"),
            dest: root.join(REPORTS_DIR).join("cmp"),
        })
    );
    refused(&["--export"]);
    refused(&["--export", "x", "--to"]);
    refused(&["--export", "x", "--into", "y"]);
    refused(&["--export", "x", "--to", "y", "z"]);
    refused(&["a", "b", "--out", "d", "--export", "x"]);
}
