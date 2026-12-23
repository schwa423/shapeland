// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu` and check 15 (R47 item 12: frames with images).

use spinext_core::Error;
use spinext_cpu::CpuRenderer;
use spinext_testkit::conformance::{self, Check};

/// `cpu` holds no images: check 15 fails wherever it makes one, with
/// [`Error::NoImages`], and nowhere else.
#[test]
fn check_15_fails_at_no_images_only() {
    let report = conformance::check_images(spinext_core::prepare, &mut CpuRenderer::new());
    let summary = report.summary(Check::Images).expect("check 15 ran");
    assert!(summary.failures > 0, "{report}");
    let only = format!("error: {}", Error::NoImages);
    for f in &report.failures {
        assert_eq!((f.rule, f.actual.as_str()), ("R49", only.as_str()), "{f}");
    }
}
