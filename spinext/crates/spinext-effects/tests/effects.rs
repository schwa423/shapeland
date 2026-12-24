// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The effects with their passes in plain Rust, on `cpu` and on `simd`
//! (design/022, step e6). What each test catches is said at its case, in
//! `common/cases.rs`. Run in release.

mod common;

use common::cases;
use common::reference::PICTURE;
use common::{cpu, simd};

/// 4 levels of 255 from an f64 Gaussian, sigma 1 to 80.
#[test]
fn against_the_gaussian() {
    cases::against_the_gaussian(cpu);
}

/// What halving and enlarging add is taken off.
#[test]
fn sigma_is_what_was_asked() {
    cases::sigma_is_what_was_asked(cpu);
}

/// A texel depends on the grid and on what is in reach alone.
#[test]
fn pieces_equal_the_whole() {
    cases::pieces_equal_the_whole(cpu);
}

/// The reference repeats itself, and its shadows fall off from full inside
/// to nothing outside. That they are the bytes of step e5 is tested where
/// those are, in `spinext-timing`.
///
/// Catches: state that one job leaves for the next; an image written with
/// another job's shadow.
#[test]
fn the_reference_repeats_itself() {
    let mut rig = cpu();
    let blurs = cases::blurs(&mut rig, PICTURE);
    assert!(blurs == cases::blurs(&mut rig, PICTURE), "blurs");
    let shadows = cases::shadows(&mut rig);
    assert!(shadows == cases::shadows(&mut rig), "shadows");
    // 400 by 300 at sigma 8, m = 1: 224 texels wide.
    let first = &shadows[0];
    assert_eq!(first[0], [0; 4], "beyond the reach");
    assert_eq!(first[224 * 87 + 112], [255; 4], "the middle");
}

/// P1 and P2 by the counters.
#[test]
fn passes_are_counted() {
    cases::passes_are_counted(cpu);
}

/// P4 by the images held and the scratch.
#[test]
fn targets_are_as_small_as_said() {
    cases::targets_are_as_small_as_said(cpu);
}

/// Section 4's four stale cases that a `Blur` can meet.
#[test]
fn a_parameter_returns() {
    cases::a_parameter_returns(cpu);
}

#[test]
fn hidden_and_changed() {
    cases::hidden_and_changed(cpu);
}

#[test]
fn cut_then_scrolled() {
    cases::cut_then_scrolled(cpu);
}

#[test]
fn fallbacks_come_and_go() {
    cases::fallbacks_come_and_go(cpu);
}

/// P8 over random sequences, on both renderers.
#[test]
fn random_sequences_on_cpu() {
    cases::random_sequences(cpu, 0..4, 60);
}

#[test]
fn random_sequences_on_simd() {
    cases::random_sequences(simd, 4..8, 60);
}

/// A fallback is the scene without the effect.
#[test]
fn a_fallback_is_no_effect() {
    cases::a_fallback_is_no_effect(cpu);
}

/// Nothing counts as made that was not.
#[test]
fn a_failed_pass_is_not_kept() {
    cases::a_failed_pass_is_not_kept(cpu);
}
