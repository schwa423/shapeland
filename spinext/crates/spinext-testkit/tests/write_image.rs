// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The image writers on hand-made targets: `goldens::write_image()`,
//! `compare::write_image_png()` and `compare::dump_images()`.

use std::path::Path;

use spinext_core::{Color, SurfaceSize, Target};
use spinext_testkit::compare::{Image, dump_images, write_image_png};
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
    assert!(!write_image_png(&path, Image::new(3, 0, &[])).unwrap());
    assert!(!path.exists());
}

#[test]
fn dump_images_writes_straight_alpha_pngs() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dump-images-alpha");
    let _ = std::fs::remove_dir_all(&dir);
    // Premultiplied (100, 100, 100, 200) is straight (128, 128, 128, 200),
    // (50, 100, 25, 128) is (100, 199, 50, 128) and (100, 100, 100, 201)
    // is (127, 127, 127, 201), by the formula in
    // `write_image_creates_its_directory_and_writes_one_straight_alpha_png()`.
    // The difference image's red is 64 + 4·d capped at 255, for d the
    // largest channel difference: d = 75 gives 255, d = 1 gives 68.
    let actual = [100, 100, 100, 200, 100, 100, 100, 200];
    let expected = [50, 100, 25, 128, 100, 100, 100, 201];
    let paths = dump_images(
        &dir,
        "alpha",
        Image::new(2, 1, &actual),
        Image::new(2, 1, &expected),
    )
    .unwrap();
    assert_eq!(
        paths,
        [
            dir.join("alpha.actual.png"),
            dir.join("alpha.expected.png"),
            dir.join("alpha.diff.png")
        ]
    );
    assert_eq!(
        decode(&paths[0]),
        (2, 1, vec![128, 128, 128, 200, 128, 128, 128, 200])
    );
    assert_eq!(
        decode(&paths[1]),
        (2, 1, vec![100, 199, 50, 128, 127, 127, 127, 201])
    );
    assert_eq!(
        decode(&paths[2]),
        (2, 1, vec![255, 0, 0, 255, 68, 0, 0, 255])
    );
}
