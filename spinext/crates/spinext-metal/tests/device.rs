// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The default Metal device's name and limits, or that there is none.
//!
//! This test does no GPU work and needs no `SPINEXT_REQUIRE_METAL`, so it
//! runs everywhere, CI included. It writes its report straight to standard
//! error, past the test harness's capture, so that the report shows in
//! every log, and it never fails for lack of a device.

use std::io::Write;

fn report(text: &str) {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{text}");
}

#[test]
fn device_report() {
    #[cfg(target_os = "macos")]
    match spinext_metal::metal::MTLCreateSystemDefaultDevice() {
        Some(device) => report(&spinext_metal::metal::DeviceReport::of(&device).to_string()),
        None => report("Metal device: none (MTLCreateSystemDefaultDevice returned nil)"),
    }
    #[cfg(not(target_os = "macos"))]
    report("Metal device: none (not macOS)");
}
