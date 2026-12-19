// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `MetalRenderer` under the second preparation (design/016 step p3-3),
//! as cases of the GPU harness (`harness`, described in `gpu.rs`): each
//! in a child process under API and shader validation, killed at its
//! timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and
//! otherwise printing a skip line and passing.
//!
//! - `flat/checks_zero`: checks 7, 11 and 14 with the adapter
//!   (`prepare_second`, t = (0, 0)).
//! - `flat/checks_shifted`: checks 11 and 14 with the seeded-t adapter
//!   (check 7 cannot take a nonzero t; see `run_r19b_checks`).
//! - `flat/mixed`: frames mixing R19 and R19b fills against `cpu`: raster
//!   values, P1, P2 and whole frames at tile sizes 4, 8 and 16.
//! - `flat/corpus`: the corpus under R19b against `cpu`, every scene at
//!   tile sizes 4, 8 and 16.
//! - `flat/goldens`: `goldens-flat.txt` at tile sizes 4, 8 and 16.
//!
//! Timeouts follow `gpu_render.rs`'s estimates for the checks they
//! repeat (check 11 about 4,100 GPU calls, check 14 about 5,600, the
//! goldens about 5,100), about 1.5 times or more.

mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// Checks 7, 11 and 14: about 10,000 GPU calls.
const CHECKS: Duration = Duration::from_secs(30 * MIN);
/// The mixed frames: twelve frames of twelve fills.
const MIXED: Duration = Duration::from_secs(3 * MIN);
/// The corpus and the goldens: about 5,100 GPU calls each, with `cpu`'s
/// renders for the corpus.
const CORPUS: Duration = Duration::from_secs(15 * MIN);

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// Checks 7, 11 and 14 with the adapter.
#[test]
fn checks_with_the_adapter() {
    run_in_child("flat/checks_zero", CHECKS);
}

/// Checks 11 and 14 with the seeded-t adapter.
#[test]
fn checks_with_seeded_t() {
    run_in_child("flat/checks_shifted", CHECKS);
}

/// Mixed frames equal `cpu`'s.
#[test]
fn mixed_frames_equal_cpu() {
    run_in_child("flat/mixed", MIXED);
}

/// The corpus under R19b equals `cpu`'s.
#[test]
fn corpus_equals_cpu() {
    run_in_child("flat/corpus", CORPUS);
}

/// `goldens-flat.txt` matches.
#[test]
fn goldens_flat_match() {
    run_in_child("flat/goldens", CORPUS);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_testkit::flat::{self, MIXED_SEEDS, prepare_second, prepare_second_shifted};

    use super::harness::{NO_DEVICE, PASSED};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| {
            let mut r = MetalRenderer::new().expect("a Metal device");
            match case {
                "flat/checks_zero" => {
                    let res = flat::run_r19b_checks(prepare_second, &mut r, true);
                    flat::assert_r19b_checks("metal, t = 0", &res, true);
                }
                "flat/checks_shifted" => {
                    let res = flat::run_r19b_checks(prepare_second_shifted, &mut r, false);
                    flat::assert_r19b_checks("metal, seeded t", &res, false);
                }
                "flat/mixed" => {
                    let m = flat::check_mixed_frames(&mut r, &mut CpuRenderer::new(), &MIXED_SEEDS);
                    flat::assert_mixed_clean("metal", &m);
                }
                "flat/corpus" => {
                    let c = flat::check_corpus_second(&mut r, &mut CpuRenderer::new());
                    flat::assert_corpus_clean("metal", &c);
                }
                "flat/goldens" => {
                    let g = flat::check_goldens_flat(&mut r);
                    flat::assert_goldens_flat_clean("metal", &g);
                }
                _ => panic!("unknown GPU case {case}"),
            }
        });
        println!("{PASSED}: {case}");
    }
}
