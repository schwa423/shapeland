// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd` and check 15 (R47 item 12: frames with images), at 1 thread and
//! at 4.

use spinext_core::Error;
use spinext_cpu::CpuRenderer;
use spinext_simd::SimdRenderer;
use spinext_testkit::conformance::{self, Check};

/// `simd` holds no images: check 15, with the comparison against `cpu`,
/// fails wherever it makes one, with [`Error::NoImages`], and nowhere
/// else.
#[test]
fn check_15_fails_at_no_images_only() {
    for threads in [1, 4] {
        let mut simd = SimdRenderer::with_threads(threads);
        let mut cpu = CpuRenderer::new();
        let report = conformance::check_images_against(spinext_core::prepare, &mut simd, &mut cpu);
        let summary = report.summary(Check::Images).expect("check 15 ran");
        assert!(summary.failures > 0, "{report}");
        let only = format!("error: {}", Error::NoImages);
        for f in &report.failures {
            assert_eq!((f.rule, f.actual.as_str()), ("R49", only.as_str()), "{f}");
        }
    }
}
