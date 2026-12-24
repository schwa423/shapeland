// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `BackdropBlur` with its passes in plain Rust, on `cpu` and on `simd`
//! (design/022, section 6, step e8). What each test catches is said at its
//! case, in `glass/cases.rs`. Run in release.

mod common;
mod glass;

use common::{cpu, simd};
use glass::cases;

/// In front, in the panel and under its root is not beneath it.
#[test]
fn what_is_beneath() {
    cases::what_is_beneath(cpu);
}

/// A panel, and a `Blur`, beneath a panel.
#[test]
fn one_over_another() {
    cases::one_over_another(cpu);
}

/// The region is the clip.
#[test]
fn no_clip_is_an_error() {
    cases::no_clip_is_an_error(cpu);
}

/// The same error whatever the root's effect does; none without an effect.
#[test]
fn a_root_with_an_effect_is_refused() {
    cases::a_root_with_an_effect_is_refused(cpu);
}

/// 4 levels of 255 from an f64 Gaussian of what is beneath.
#[test]
fn against_the_gaussian() {
    cases::against_the_gaussian(cpu);
}

/// Byte for byte the scene drawn by hand as two lists.
#[test]
fn equals_two_lists() {
    cases::equals_two_lists(cpu);
}

/// The frame is not cut, and the second render is of what is in reach.
#[test]
fn the_frames_own_items_are_drawn_once() {
    cases::the_frames_own_items_are_drawn_once(cpu);
}

/// Sigma in the node's units.
#[test]
fn sigma_is_scaled() {
    cases::sigma_is_scaled(cpu);
}

/// P1 and P2 for a backdrop, by the counters.
#[test]
fn kept_or_remade() {
    cases::kept_or_remade(cpu);
}

/// The reach, by whole texels, on each side.
#[test]
fn the_edge_of_what_is_read() {
    cases::the_edge_of_what_is_read(cpu);
}

/// Order, root, grant and clip.
#[test]
fn what_was_read_changes() {
    cases::what_was_read_changes(cpu);
}

/// Level one alone, and what a longer reach adds.
#[test]
fn sigma_changes() {
    cases::sigma_changes(cpu);
}

/// Section 4's second stale case.
#[test]
fn hidden_and_changed() {
    cases::hidden_and_changed(cpu);
}

/// The surface's edge does not end what is beneath.
#[test]
fn a_change_beyond_the_surface() {
    cases::a_change_beyond_the_surface(cpu);
}

/// Section 5's rule, exactly, within the region.
#[test]
fn damage_grows_by_the_reach() {
    cases::damage_grows_by_the_reach(cpu);
}

/// The front-most, from the scene alone; the others over the sharp backdrop.
#[test]
fn over_the_limit() {
    cases::over_the_limit(cpu);
}

/// The other ways to fall back.
#[test]
fn a_fallback_is_no_effect() {
    cases::a_fallback_is_no_effect(cpu);
}

/// What a limit by area would charge.
#[test]
fn the_second_render_is_known_beforehand() {
    cases::the_second_render_is_known_beforehand(cpu);
}

/// P4 and section 4's sum.
#[test]
fn charged_and_held_as_a_blur() {
    cases::charged_and_held_as_a_blur(cpu);
}

/// The scratch and the hidden go first.
#[test]
fn the_hidden_make_room() {
    cases::the_hidden_make_room(cpu);
}

/// Nothing counts as made that was not.
#[test]
fn a_failed_pass_is_not_kept() {
    cases::a_failed_pass_is_not_kept(cpu);
}

/// Nothing of a frame that was given up is relied on, nor its damage lost.
#[test]
fn an_abandoned_frame() {
    cases::an_abandoned_frame(cpu);
}

/// What comes, goes or changes places beneath, a panel among it, is not told.
#[test]
fn a_changed_order_is_not_told() {
    cases::a_changed_order_is_not_told(cpu);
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
