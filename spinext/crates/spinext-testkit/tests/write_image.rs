// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The image writers on hand-made targets: `goldens::write_image()` and
//! `compare::write_image_png()`.

use std::path::Path;

use spinext_core::{Color, SurfaceSize, Target};
use spinext_testkit::compare::{Image, write_image_png};
use spinext_testkit::goldens::write_image;

/// The RGBA bytes of the PNG at `path`.
fn decode(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

#[test]
fn write_image_creates_its_directory_and_writes_one_straight_alpha_png() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("write-image");
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("new");
    assert!(!dir.exists());
    // A half-transparent pixel and an opaque one, premultiplied. Straight
    // alpha is ⌊(c·255 + ⌊a/2⌋) / a⌋: with a = 128, 50 → 100, 100 → 199,
    // 25 → 50; with a = 255 the channels are unchanged.
    let mut target = Target::new(SurfaceSize::new(2, 1));
    target.set_pixel(0, 0, Color::new(50, 100, 25, 128));
    target.set_pixel(1, 0, Color::new(10, 20, 30, 255));
    let path = write_image(&dir, "group/scene", &target).unwrap();
    assert_eq!(path, dir.join("group_scene.png"));
    let files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(files, ["group_scene.png"]);
    assert_eq!(
        decode(&path),
        (2, 1, vec![100, 199, 50, 128, 10, 20, 30, 255])
    );
}

#[test]
fn write_image_png_of_an_empty_image_writes_nothing() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("write-image-png-empty");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("empty.png");
    assert!(!write_image_png(&path, Image::new(0, 3, &[])).unwrap());
    assert!(!path.exists());
}
