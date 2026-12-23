// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernels of images (design/024) alone on the GPU against the staged
//! model, as cases of the GPU harness (`harness`, described in `gpu.rs`):
//! each in a child process under API and shader validation, killed at its
//! timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and
//! otherwise printing a skip line and passing.
//!
//! Every input is dispatched twice, and both runs' bytes are compared with
//! each other and with the model's: a kernel whose result depends on more
//! than its input differs from itself. Rows that no valid frame gives are
//! among the inputs; the kernels clamp every index they take from them,
//! as the model does.
//!
//! The cases are ignored until step i5 writes the kernels
//! (`#[ignore = "i5"]`). They are in the order to run them the first time:
//! the smallest dispatches first.

mod harness;
mod image_cases;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, SMALL, run_in_child};

/// The image form on 40 scenes at three tile sizes: 240 dispatches.
const COMPOSITE: Duration = Duration::from_secs(4 * 60);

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

/// The upload: 0 to 70,000 staged words, those outside the pool included.
///
/// Mutations: the value and the destination exchanged; the last word of a
/// threadgroup's 256 left out.
#[test]
#[ignore = "i5"]
fn a_upload() {
    run_in_child("image_kernels/upload", SMALL);
}

/// The growth copy: tables of 0 to 900 ranges, ranges of one word and of
/// 40,000, rows reaching past both pools.
///
/// Mutations: the search one step short; `first` added and not taken off.
#[test]
#[ignore = "i5"]
fn b_copy() {
    run_in_child("image_kernels/copy", SMALL);
}

/// The image form of composite on one paint of a small image at each m.
///
/// Mutations: a shift of m in place of m + 1; an arithmetic shift in place
/// of a logical one, or the reverse, on a negative coordinate.
#[test]
#[ignore = "i5"]
fn c_composite_small() {
    run_in_child("image_kernels/composite_small", SMALL);
}

/// The image form on the golden scenes with images and on generated ones,
/// some moved by parts of a tile so that their pixels' coordinates before
/// the clip are negative.
///
/// Mutations: the test of the opaque mark dropped; a coverage image's
/// colour read from the instance's row; the opacity applied twice.
#[test]
#[ignore = "i5"]
fn d_composite_scenes() {
    run_in_child("image_kernels/composite_scenes", COMPOSITE);
}

/// The image form on frames without paints writes what the plain form
/// writes.
#[test]
#[ignore = "i5"]
fn e_composite_plain() {
    run_in_child("image_kernels/composite_plain", COMPOSITE);
}

/// The image form on rows past every table.
#[test]
#[ignore = "i5"]
fn f_composite_clamps() {
    run_in_child("image_kernels/composite_clamps", SMALL);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::{Color, Frame, ImageId, ImageKind, Paint, SurfaceSize, TexelRect, TileSize};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::composite::Rgba8;
    use spinext_metal::model::image::{self, CopyRow, ImageInputs, UploadWord};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::ImageHooks;
    use spinext_testkit::goldens::{self, ImageGoldenScene};
    use spinext_testkit::rng::Rng;

    use super::harness::{NO_DEVICE, PASSED};
    use super::image_cases::{
        StagedImages, assert_words, cover_fill, desc, generated, random_image, whole,
    };
    use super::stage_check::{Staged, all_staged};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "image_kernels/upload" => upload(),
            "image_kernels/copy" => copy(),
            "image_kernels/composite_small" => composite_small(),
            "image_kernels/composite_scenes" => composite_scenes(),
            "image_kernels/composite_plain" => composite_plain(),
            "image_kernels/composite_clamps" => composite_clamps(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer() -> MetalRenderer {
        MetalRenderer::new().expect("a Metal device")
    }

    fn words(rng: &mut Rng, n: usize) -> Vec<u32> {
        (0..n).map(|_| rng.next_u64() as u32).collect()
    }

    fn upload() {
        let mut r = renderer();
        let mut rng = Rng::new(0x1AA_0080);
        for n in [0usize, 1, 2, 255, 256, 257, 5000, 70_000] {
            let pool = words(&mut rng, 80_000);
            // One in 50 destinations is past the pool.
            let mut at: Vec<u32> = (0..80_000).collect();
            rng.shuffle(&mut at);
            for a in at.iter_mut().step_by(50) {
                *a = [80_000, 80_001, 1 << 30, u32::MAX][rng.below(4)];
            }
            let staged: Vec<UploadWord> = at[..n]
                .iter()
                .map(|&at| UploadWord {
                    at,
                    value: rng.next_u64() as u32,
                })
                .collect();
            let mut want = pool.clone();
            image::upload(&staged, &mut want);
            let runs = [0, 1].map(|_| {
                let mut got = pool.clone();
                r.run_upload(&staged, &mut got);
                got
            });
            assert!(runs[0] == runs[1], "{n} words: two runs differ");
            assert_words(&format!("{n} words"), "pool", &runs[0], &want);
        }
    }

    fn copy() {
        let mut r = renderer();
        let mut rng = Rng::new(0x1AA_0081);
        for (n, longest) in [
            (0usize, 1),
            (1, 1),
            (1, 40_000),
            (2, 300),
            (7, 9000),
            (900, 90),
        ] {
            let mut ranges = Vec::new();
            let mut at = 0u32;
            for _ in 0..n {
                at += rng.below(6) as u32;
                let len = 1 + rng.below(longest) as u32;
                ranges.push((at, len));
                at += len;
            }
            rng.shuffle(&mut ranges);
            let old = words(&mut rng, at as usize + 10);
            // Two rows reach past the old pool, and one past the new.
            if n > 100 {
                ranges.push((old.len() as u32 - 2, 9));
                ranges.push((1 << 31, 9));
            }
            let mut total = 0;
            let rows: Vec<CopyRow> = ranges
                .iter()
                .map(|&(base, len)| {
                    let row = CopyRow { first: total, base };
                    total += len;
                    row
                })
                .collect();
            for new_len in [old.len() * 2, old.len() - 5] {
                let new = words(&mut rng, new_len);
                let mut want = new.clone();
                image::copy_live(&rows, total, &old, &mut want);
                let runs = [0, 1].map(|_| {
                    let mut got = new.clone();
                    r.run_copy_live(&rows, total, &old, &mut got);
                    got
                });
                let what = format!("{n} ranges into {new_len} words");
                assert!(runs[0] == runs[1], "{what}: two runs differ");
                assert_words(&what, "new pool", &runs[0], &want);
            }
        }
    }

    /// Runs the image form on `s` twice and requires `target` and `counts`
    /// of both runs.
    fn check(
        r: &mut MetalRenderer,
        s: &Staged,
        images: &ImageInputs<'_>,
        (target, counts): (&[u32], &[u32]),
    ) {
        let runs = [0, 1].map(|_| {
            let mut got = s.target_in.clone();
            let mut n = s.placed.counts.clone();
            r.run_composite_images(&s.composite_inputs(), images, &mut got, &mut n);
            (got, n)
        });
        assert!(runs[0] == runs[1], "{}: two runs differ", s.what);
        assert_words(&s.what, "target", &runs[0].0, target);
        assert_words(&s.what, "counts", &runs[0].1, counts);
    }

    fn check_scene(r: &mut MetalRenderer, scene: &ImageGoldenScene) {
        for tile in TileSize::ALL {
            let s = StagedImages::run(scene, tile);
            let want = (&s.staged.target_out[..], &s.staged.counts_out[..]);
            check(r, &s.staged, &s.images(), want);
        }
    }

    /// One paint of an inner rectangle of a small image of `kind` at `m`,
    /// its origin left of and above the surface.
    fn small(kind: ImageKind, m: u8) -> ImageGoldenScene {
        let mut rng = Rng::new(0x1AA_0082 + u64::from(m));
        let image = random_image(&mut rng, desc(7, 6, kind, false));
        let mut frame = Frame::new(SurfaceSize::new(40, 24), Color::new(20, 30, 40, 255));
        let color = Color::new(90, 20, 130, 200);
        frame.instances = vec![whole(spinext_core::RasterId(0), color, 230)];
        frame.paints = vec![Paint {
            instance: 0,
            image: ImageId(0),
            source: TexelRect::new(1, 1, 6, 5),
            ax: -2 * (1 << m) - 1,
            ay: -(1 << m) - 1,
            m,
        }];
        ImageGoldenScene {
            name: format!("{kind:?} at m = {m}"),
            fills: vec![cover_fill()],
            images: vec![image],
            frame,
        }
    }

    fn composite_small() {
        let mut r = renderer();
        for m in 0..=8 {
            check_scene(&mut r, &small(ImageKind::Color, m));
            check_scene(&mut r, &small(ImageKind::Coverage, m));
        }
    }

    fn composite_scenes() {
        let mut r = renderer();
        for scene in goldens::image_scenes() {
            check_scene(&mut r, &scene);
        }
        let size = SurfaceSize::new(61, 50);
        for (seed, by) in [(1, (0, 0)), (2, (-7, -5)), (3, (-23, 9)), (4, (18, -31))] {
            check_scene(&mut r, &generated(seed, size, by));
        }
    }

    fn composite_plain() {
        let mut r = renderer();
        let images = StagedImages::run(&small(ImageKind::Color, 1), TileSize::T16);
        for (_, runs) in all_staged() {
            for s in runs {
                check(&mut r, &s, &images.images(), (&s.target_out, &s.counts_out));
            }
        }
    }

    /// Each row of a valid frame changed so that an index leaves its
    /// table; the model gives what the clamps make of it.
    fn composite_clamps() {
        let mut r = renderer();
        for kind in [ImageKind::Color, ImageKind::Coverage] {
            for fault in 0..8 {
                let mut s = StagedImages::run(&small(kind, 1), TileSize::T16);
                let (image, paint) = (&mut s.tables.images[0], &mut s.tables.paints[0]);
                match fault {
                    0 => paint.image = u32::MAX,
                    1 => paint.end = 8192 | 8192 << 16,
                    2 => paint.form = (paint.form & !15) | 15,
                    3 => image.words = 3,
                    4 => image.base = u32::MAX - 2,
                    5 => image.stride = u32::MAX,
                    6 => (paint.first, paint.end) = (5 | 4 << 16, 2 | 1 << 16),
                    _ => s.staged.tables.instances[0].reserved0 = u32::MAX,
                }
                s.staged.what = format!("{}, fault {fault}", s.staged.what);
                let mut target = s.staged.target_in.clone();
                let mut counts = s.staged.placed.counts.clone();
                let inputs = s.staged.composite_inputs();
                image::composite_images::<Rgba8>(&inputs, &s.images(), &mut target, &mut counts);
                check(&mut r, &s.staged, &s.images(), (&target, &counts));
            }
        }
    }
}
