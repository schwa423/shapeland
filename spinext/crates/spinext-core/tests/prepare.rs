// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shared preparation function against conformance check 1.

use spinext_testkit::conformance::{self, Check};

/// Check 1 (preparation): the prepare fixtures bit for bit, the worked
/// examples, and the errors preparation can raise.
#[test]
#[ignore = "s1-2 implements preparation and removes this mark"]
fn conforms_to_check_1_preparation() {
    let report = conformance::check_preparation(spinext_core::prepare);
    let summary = report
        .summary(Check::Preparation)
        .unwrap_or_else(|| panic!("check 1 did not report\n{report}"));
    assert!(!summary.skipped, "check 1 was skipped\n{report}");
    assert!(summary.cases > 0, "check 1 ran no cases\n{report}");
    assert_eq!(summary.failures, 0, "check 1 failed\n{report}");
    assert!(report.is_ok(), "check 1 failed\n{report}");
}
