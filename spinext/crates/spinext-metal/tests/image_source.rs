// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Frames without images keep their kernels (design/024, section 5): the
//! generated source of every kernel file, with the blocks between
//! [`msl::IMAGES_BEGIN`] and [`msl::IMAGES_END`] stripped, hashes to what
//! it was before `metal` could draw an image.
//!
//! The files are read here as the crate includes them. What the renderer
//! in fact compiles is compared with these hashes by the GPU case
//! `images/sources` (`gpu_image_plain.rs`).

mod image_sources;

use image_sources::{PLAIN, sources, stripped};
use spinext_metal::msl;
use spinext_testkit::goldens::fnv1a64;

/// Every kernel file's generated source, its image blocks stripped, is
/// the stored one.
///
/// Mutations: a space added to `composite.metal` outside a block; a field
/// of `CompositeParams` renamed; a constant added to the header.
#[test]
fn stripped_sources_are_the_stored_ones() {
    let got: Vec<(&str, u64)> = sources()
        .iter()
        .map(|(name, text)| (*name, fnv1a64(stripped(text).as_bytes())))
        .collect();
    assert_eq!(got, PLAIN, "(file, hash of its stripped source)");
}

/// The strip removes whole blocks, markers included, and nothing else.
#[test]
fn the_strip_removes_marked_blocks_only() {
    let (b, e) = (msl::IMAGES_BEGIN, msl::IMAGES_END);
    let text = format!("a\n{b}\nb\n{e}\nc\n    {b}\n    d\n    {e}\ne // x\n");
    assert_eq!(stripped(&text), "a\nc\ne // x\n");
    assert_eq!(stripped("no block\nat all"), "no block\nat all");
}

/// A block that is not closed, or closed twice, is an error, not a
/// silently shorter source.
#[test]
fn unmatched_markers_are_refused() {
    let (b, e) = (msl::IMAGES_BEGIN, msl::IMAGES_END);
    for text in [
        format!("a\n{b}\nb\n"),
        format!("a\n{e}\nb\n"),
        format!("{b}\n{b}\n{e}\n{e}\n"),
    ] {
        let r = std::panic::catch_unwind(|| stripped(&text));
        assert!(r.is_err(), "{text:?}");
    }
}
