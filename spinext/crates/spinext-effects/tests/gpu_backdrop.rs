// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `BackdropBlur` with its passes on the GPU (design/022, section 6, step
//! e8), macOS only and only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip
//! line and a pass; with it a Metal device is required). What each test
//! catches is said at its case, in `glass/cases.rs`.
//!
//! [`validated`] runs a small panel in a child under Metal's validation with
//! a timeout: run it first. The others run without validation, whose other
//! code can hide a kernel that does not repeat itself.

#![cfg(target_os = "macos")]

mod common;
mod glass;
#[path = "../../spinext-metal/tests/harness/mod.rs"]
mod harness;

use std::time::Duration;

use common::{cpu, metal};
use glass::cases;
use harness::{CASE_VAR, PASSED, REQUIRE_VAR, require_metal, run_in_child};

const VALIDATED: &str = "backdrop/validated";

/// Whether to run `test`; says so if not.
fn runs(test: &str) -> bool {
    if !require_metal() {
        eprintln!("SKIPPED: {test}: set {REQUIRE_VAR}=1 to run it");
    }
    require_metal()
}

/// A panel over a little text under full validation: no access out of
/// bounds, no message.
///
/// Catches: a fragment or an image of another size than the job says; a
/// resource that is not declared.
#[test]
fn validated() {
    run_in_child(VALIDATED, Duration::from_secs(120));
}

/// The body of [`validated`]'s child. The parent runs it by its name, so it
/// is not ignored; without a case it does nothing.
#[test]
fn child() {
    let Ok(case) = std::env::var(CASE_VAR) else {
        return;
    };
    assert_eq!(case, VALIDATED);
    cases::realistic(&mut metal(), [96, 64]);
    println!("{PASSED}: {case}");
}

/// The panel over a page of text of 256 x 192 and one of 1024 x 768, partly
/// beyond the surface's first corner, so that negative places are read, at m
/// = 0 to 4: made twice from nothing on one renderer the surface has the same
/// bytes, and they are the CPU form's within one level of 255. The largest
/// differences are printed.
///
/// Section 6 asks for no kernel that `Blur` has not. If e8 brings one, it is
/// to be dispatched twice by itself as well (`gpu_edges.rs`,
/// `each_kernel_twice`).
///
/// Catches: a kernel that does not repeat on opaque input, which e6's tests
/// do not have; scratch of the panel before read as this one's.
#[test]
fn twice_and_as_the_reference() {
    if !runs("twice_and_as_the_reference") {
        return;
    }
    let (mut gpu, mut reference) = (metal(), cpu());
    let mut bad = Vec::new();
    for size in [[256, 192], [1024, 768]] {
        let first = cases::realistic(&mut gpu, size);
        let second = cases::realistic(&mut gpu, size);
        let want = cases::realistic(&mut reference, size);
        for (((sigma, a), (_, b)), (_, want)) in first.iter().zip(&second).zip(&want) {
            assert!(a == b, "{size:?}, sigma {sigma}: two runs differ");
            let off = a.iter().zip(want).map(|(a, w)| a.abs_diff(*w)).max();
            eprintln!("{size:?}, sigma {sigma}: at most {off:?}");
            if off > Some(1) {
                bad.push(format!("{size:?}, sigma {sigma}: {off:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "over a level: {bad:?}");
}

/// What is beneath, and no clip.
#[test]
fn what_is_beneath() {
    if runs("what_is_beneath") {
        cases::what_is_beneath(metal);
        cases::one_over_another(metal);
        cases::no_clip_is_an_error(metal);
        cases::a_root_with_an_effect_is_refused(metal);
    }
}

/// The Gaussian's bound, the scene as two lists, and the frame's items.
#[test]
fn pixels() {
    if runs("pixels") {
        cases::against_the_gaussian(metal);
        cases::equals_two_lists(metal);
        cases::the_frames_own_items_are_drawn_once(metal);
        cases::sigma_is_scaled(metal);
    }
}

/// Kept or remade, by the counters.
#[test]
fn kept_or_remade() {
    if runs("kept_or_remade") {
        cases::kept_or_remade(metal);
        cases::the_edge_of_what_is_read(metal);
        cases::what_was_read_changes(metal);
        cases::sigma_changes(metal);
        cases::hidden_and_changed(metal);
        cases::a_change_beyond_the_surface(metal);
    }
}

/// Damage, the limit, the bytes and a call that fails.
#[test]
fn damage_and_limits() {
    if runs("damage_and_limits") {
        cases::damage_grows_by_the_reach(metal);
        cases::over_the_limit(metal);
        cases::a_fallback_is_no_effect(metal);
        cases::the_second_render_is_known_beforehand(metal);
        cases::charged_and_held_as_a_blur(metal);
        cases::the_hidden_make_room(metal);
        cases::a_failed_pass_is_not_kept(metal);
        cases::an_abandoned_frame(metal);
        cases::a_changed_order_is_not_told(metal);
    }
}

/// P8 over random sequences.
#[test]
fn random_sequences() {
    if runs("random_sequences") {
        cases::random_sequences(metal, 8..12, 60);
    }
}
