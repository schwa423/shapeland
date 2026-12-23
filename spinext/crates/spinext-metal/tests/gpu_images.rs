// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `metal` and check 15 (R47 item 12: frames with images), as a case of
//! the GPU harness (`harness`, described in `gpu.rs`): in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.

mod harness;

use std::env;

use harness::{CASE_VAR, SMALL, run_in_child};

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

/// `metal` holds no images: check 15, with the comparison against `cpu`,
/// fails wherever it makes one, with `NoImages`, and nowhere else.
#[test]
fn check_15_fails_at_no_images_only() {
    run_in_child("images/no_images", SMALL);
}

#[cfg(target_os = "macos")]
mod cases {
    use super::harness::PASSED;
    use spinext_core::Error;
    use spinext_cpu::CpuRenderer;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_testkit::conformance::{self, Check};

    pub fn run(case: &str) {
        match case {
            "images/no_images" => no_images(),
            other => panic!("no case {other}"),
        }
        println!("{PASSED}: {case}");
    }

    fn no_images() {
        let mut metal = MetalRenderer::new().expect("a Metal device");
        let mut cpu = CpuRenderer::new();
        let report = conformance::check_images_against(spinext_core::prepare, &mut metal, &mut cpu);
        let summary = report.summary(Check::Images).expect("check 15 ran");
        assert!(summary.failures > 0, "{report}");
        let only = format!("error: {}", Error::NoImages);
        for f in &report.failures {
            assert_eq!((f.rule, f.actual.as_str()), ("R49", only.as_str()), "{f}");
        }
    }
}
