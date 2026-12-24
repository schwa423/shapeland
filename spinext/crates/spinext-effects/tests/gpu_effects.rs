// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The effects with their passes on the GPU (design/022, step e6), macOS
//! only and only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and
//! a pass; with it a Metal device is required). What each test catches is
//! said at its case, in `common/cases.rs`.
//!
//! [`validated`] runs every kernel in a child under Metal's validation with
//! a timeout: run it first after a kernel changes. The others run without
//! validation, whose other code can hide a kernel that does not repeat
//! itself.

#![cfg(target_os = "macos")]

mod common;
#[path = "../../spinext-metal/tests/harness/mod.rs"]
mod harness;

use std::time::Duration;

use common::reference::PICTURE;
use common::{cases, cpu, metal};
use harness::{CASE_VAR, PASSED, REQUIRE_VAR, require_metal, run_in_child};

const VALIDATED: &str = "effects/validated";

/// Whether to run `test`; says so if not.
fn runs(test: &str) -> bool {
    if !require_metal() {
        eprintln!("SKIPPED: {test}: set {REQUIRE_VAR}=1 to run it");
    }
    require_metal()
}

/// The largest difference of a channel, and where.
fn most(a: &[[u8; 4]], b: &[[u8; 4]]) -> (u8, usize) {
    assert_eq!(a.len(), b.len());
    let each = a.iter().zip(b).enumerate();
    let off = each.map(|(i, (a, b))| ((0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap(), i));
    off.max_by_key(|(off, _)| *off).unwrap_or_default()
}

/// Every kernel on a small input under full validation: no access out of
/// bounds, no message.
///
/// Catches: an index that is not clamped; a resource that is not declared.
#[test]
fn validated() {
    run_in_child(VALIDATED, Duration::from_secs(120));
}

/// The body of [`validated`]'s child.
#[test]
fn child() {
    let Ok(case) = std::env::var(CASE_VAR) else {
        return;
    };
    assert_eq!(case, VALIDATED);
    let mut rig = metal();
    cases::blurs(&mut rig, [96, 64]);
    cases::shadows(&mut rig);
    println!("{PASSED}: {case}");
}

/// Each kernel dispatched twice on realistic input gives the same bytes: a
/// page of text of 1024 × 768 and one of 256 × 192 at six sigmas, texels at
/// negative places among them, and ten shadows; and those are the CPU
/// form's within one level of 255. The largest differences are printed.
///
/// Choice: the bound is 1. Both forms round one value to a byte, and
/// 16-bit floats and `f32` put the two values well under a level apart.
///
/// Catches: a kernel whose compiled form is not repeatable; scratch of 8
/// bits; a weight or a corner of the closed form lost to `f32`.
#[test]
fn kernels_repeat_and_equal_the_reference() {
    if !runs("kernels_repeat_and_equal_the_reference") {
        return;
    }
    let (mut gpu, mut reference) = (metal(), cpu());
    let mut bad = Vec::new();
    for size in [PICTURE, [1024, 768]] {
        let first = cases::blurs(&mut gpu, size);
        assert!(first == cases::blurs(&mut gpu, size), "blurs of {size:?}");
        let want = cases::blurs(&mut reference, size);
        for ((sigma, got), (_, want)) in first.iter().zip(&want) {
            let (off, at) = most(got, want);
            eprintln!("blur of {size:?}, sigma {sigma:?}: at most {off}, texel {at}");
            if off > 1 {
                bad.push(format!("blur of {size:?}, sigma {sigma:?}: {off}"));
            }
        }
    }
    let first = cases::shadows(&mut gpu);
    assert!(first == cases::shadows(&mut gpu), "shadows");
    let want = cases::shadows(&mut reference);
    for (i, (got, want)) in first.iter().zip(&want).enumerate() {
        let (off, at) = most(got, want);
        eprintln!("shadow {i}: at most {off}, texel {at}");
        if off > 1 {
            bad.push(format!("shadow {i}: {off}"));
        }
    }
    assert!(bad.is_empty(), "over a level: {bad:?}");
}

/// 4 levels of 255 from an f64 Gaussian, and sigma within 1%.
#[test]
fn against_the_gaussian() {
    if runs("against_the_gaussian") {
        cases::against_the_gaussian(metal);
        cases::sigma_is_what_was_asked(metal);
    }
}

/// A texel depends on the grid and on what is in reach alone.
#[test]
fn pieces_equal_the_whole() {
    if runs("pieces_equal_the_whole") {
        cases::pieces_equal_the_whole(metal);
    }
}

/// P1, P2 and P4 by the counters, with the GPU's dispatches.
#[test]
fn passes_and_targets_are_counted() {
    if runs("passes_and_targets_are_counted") {
        cases::passes_are_counted(metal);
        cases::targets_are_as_small_as_said(metal);
    }
}

/// Section 4's four stale cases that a `Blur` can meet, and a call that
/// fails.
#[test]
fn nothing_stale_in_sequences() {
    if runs("nothing_stale_in_sequences") {
        cases::a_parameter_returns(metal);
        cases::hidden_and_changed(metal);
        cases::cut_then_scrolled(metal);
        cases::fallbacks_come_and_go(metal);
        cases::a_failed_pass_is_not_kept(metal);
    }
}

/// P8 over random sequences.
#[test]
fn random_sequences() {
    if runs("random_sequences") {
        cases::random_sequences(metal, 8..12, 60);
    }
}
