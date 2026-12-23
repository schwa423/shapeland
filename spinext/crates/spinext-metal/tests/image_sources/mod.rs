// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The generated source of each kernel file, assembled as the renderer
//! assembles it, and the hashes each had before `metal` could draw an
//! image (design/024, section 5).

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use spinext_metal::msl;

/// (kernel file, `fnv1a64` of its generated source with its image blocks
/// stripped).
pub const PLAIN: [(&str, u64); 5] = [
    ("composite.metal", 0x267c_b751_af7c_4d55),
    ("place.metal", 0x1006_e12b_5397_0778),
    ("rasterize.metal", 0x2712_2cb8_adfd_eda2),
    ("flat.metal", 0x87f7_1d5b_cd40_30f1),
    ("xform.metal", 0x9697_c721_e4e4_f7cd),
];

/// `source` without its image blocks.
pub fn stripped(source: &str) -> String {
    msl::without_images(source)
}

/// Each kernel file's generated source: the header, the kernel structs
/// and what the file is compiled with.
pub fn sources() -> Vec<(&'static str, String)> {
    let raster = msl::with_scan("RASTER_THREADS", include_str!("../../src/rasterize.metal"));
    let place = msl::with_scan("PLACE_THREADS", include_str!("../../src/place.metal"));
    let (batch, constants) = (msl::batch_declarations(), msl::flat_constants());
    let flat = msl::flat_declarations();
    let bodies = [
        (
            "composite.metal",
            include_str!("../../src/composite.metal").to_owned(),
        ),
        ("place.metal", place),
        ("rasterize.metal", format!("{batch}\n{constants}\n{raster}")),
        (
            "flat.metal",
            format!(
                "{batch}\n{constants}\n{flat}\n{}",
                include_str!("../../src/flat.metal")
            ),
        ),
        (
            "xform.metal",
            include_str!("../../src/xform.metal").to_owned(),
        ),
    ];
    bodies
        .into_iter()
        .map(|(name, body)| (name, msl::kernel_source(&body)))
        .collect()
}
