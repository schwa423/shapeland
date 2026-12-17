// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packed keys at the boundaries of their field widths, on the GPU
//! (design/007, "Keys packed into the bits a frame uses"; its testing
//! plan's "packed keys at every field width boundary"), as cases of the
//! GPU harness (`harness`, described in `gpu.rs`): in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! Hand-made frames at T8, each with the key `FrameKey::for_frame` gives
//! its damage box, instance count and clip group:
//! - instance counts 1, 2, 3, 4, 5, 16, 17, 256 and 257 (instance bits 0,
//!   1, 2, 2, 3, 4, 5, 8 and 9) over a box of 3 × 1 tiles;
//! - boxes of 1 × 1, 1 × 2, 2 × 1, 2^k × 1 and (2^k + 1) × 1 tiles and
//!   their transposes for k = 4 and 8 (row and column bits 0, 1, k and
//!   k + 1) with one instance and with three;
//! - each without a clip group (slot bits 0) and with one (slot bits 1).
//!
//! For each frame, place, sort, segment and composite, each alone on the
//! GPU, equal the model's packed stages (`stage_check::PackedStaged`)
//! byte for byte, and a whole render's pixels equal `cpu`'s.

mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// About a hundred small frames, four stages and two renders each.
const WIDTHS: Duration = Duration::from_secs(5 * 60);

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

/// Instance counts at the boundaries of the instance field's width.
///
/// Mutation checked: `KeyShifts::packed()` shifting `tx` by
/// `k + instance_bits.max(1)` fails this test on place's keys for one
/// instance (`tx` one bit high).
#[test]
fn instance_widths() {
    run_in_child("widths/instances", WIDTHS);
}

/// Damage boxes at the boundaries of the row and column fields' widths.
///
/// Mutation checked: the same `tx` shift fails this test on place's keys
/// for one instance over a box of 16 × 1 tiles. (Over 2 × 1 tiles `tx`
/// is bit 63, where the shift's clamp to 63 hides it.)
#[test]
fn box_widths() {
    run_in_child("widths/boxes", WIDTHS);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::layout::FrameKey;
    use spinext_core::{
        Color, FillRule, Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target,
        TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_testkit::compare::compare_exact;

    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{
        PackedStaged, assert_buffers_equal, composite_buffers, fill, group, instance,
        packed_place_buffers, packed_sort_buffers, rect, segment_buffers,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| match case {
            "widths/instances" => instances(),
            "widths/boxes" => boxes(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// The tile size of every frame.
    const TILE: TileSize = TileSize::ALL[1];

    /// The tile's side in pixels.
    const T: i32 = 8;

    const COLORS: [Color; 3] = [
        Color::new(200, 0, 0, 200),
        Color::new(0, 180, 0, 255),
        Color::new(0, 0, 160, 160),
    ];

    /// A frame of `size` whose damage is the box of `columns` × `rows`
    /// tiles from tile (0, 0), with `instances` instances of fill 0 and,
    /// with `clip`, every instance in one group clipped by fill 1.
    struct WidthFrame {
        what: String,
        fills: Vec<PreparedFill>,
        frame: Frame,
        key: FrameKey,
    }

    fn width_frame(columns: u32, rows: u32, instances: u32, clip: bool) -> WidthFrame {
        let (w, h) = (columns as i32 * T, rows as i32 * T);
        let size = SurfaceSize::new(w as u32 + 5, h as u32 + 3);
        let fills = vec![
            fill(rect(0, 0, w, h), FillRule::NonZero),
            fill(rect(2, 1, w, h), FillRule::NonZero),
        ];
        let mut frame = Frame::new(size, Color::new(10, 10, 10, 255));
        let g = u32::from(clip);
        if clip {
            frame.groups = vec![group(0, 255, Some((RasterId(1), 0, 0)))];
        }
        frame.instances = (0..instances as i32)
            .map(|k| {
                instance(
                    RasterId(0),
                    k % 3,
                    k / 3 % 3,
                    COLORS[k as usize % COLORS.len()],
                    g,
                )
            })
            .collect();
        frame.damage = vec![Rect::new(0, 0, w, h)];
        WidthFrame {
            what: format!("{columns} × {rows} tiles, {instances} instances, clip group {clip}"),
            fills,
            frame,
            key: FrameKey::for_frame(rows, columns, instances, clip),
        }
    }

    /// Runs the four stages of `f` alone on `r` against the model's, and
    /// a whole render of `f` on a fresh renderer against `cpu`'s.
    fn check(r: &mut MetalRenderer, f: &WidthFrame) {
        let s = PackedStaged::run(&f.what, &f.fills, &f.frame, TILE);
        let what = &s.what;
        assert_eq!(s.key, f.key, "{what}: the model's key");
        let pool = s.pool.view();
        let placed = r.run_place_packed(&s.items, &s.tables, &pool, &s.damage, s.tile, s.key);
        assert_buffers_equal(
            &format!("{what}, place"),
            &packed_place_buffers(&placed, s.tile, s.key),
            &packed_place_buffers(&s.placed, s.tile, s.key),
        );
        let sorted = r.run_sort_packed(&s.placed.keys, s.key);
        assert_buffers_equal(
            &format!("{what}, sort"),
            &packed_sort_buffers(&sorted, s.key),
            &packed_sort_buffers(&s.sorted, s.key),
        );
        let ranges = r.run_segment_packed(&s.sorted, &s.damage, s.key);
        assert_buffers_equal(
            &format!("{what}, segment"),
            &segment_buffers(&ranges),
            &segment_buffers(&s.ranges),
        );
        let width = s.size.width;
        let mut target = s.target_in.clone();
        let mut counts = s.placed.counts.clone();
        r.run_composite_packed(&s.composite_inputs(), s.key, &mut target, &mut counts);
        assert_buffers_equal(
            &format!("{what}, composite"),
            &composite_buffers(&target, &counts, width),
            &composite_buffers(&s.target_out, &s.counts_out, width),
        );

        let size = f.frame.size;
        let mut gpu = MetalRenderer::new().expect("a Metal device");
        let mut cpu = CpuRenderer::new();
        let ids = gpu.rasterize_all(&f.fills).expect("the fills rasterize");
        let cpu_ids = cpu.rasterize_all(&f.fills).expect("the fills rasterize");
        let expected: Vec<RasterId> = (0..f.fills.len() as u32).map(RasterId).collect();
        assert_eq!((ids, cpu_ids), (expected.clone(), expected), "{what}: ids");
        let (mut got, mut want) = (Target::new(size), Target::new(size));
        gpu.render(&f.frame, TILE, &mut got).expect("render");
        cpu.render(&f.frame, TILE, &mut want).expect("cpu render");
        let cmp = compare_exact(&got, &want);
        assert!(cmp.equal(), "{what}: render differs from cpu: {cmp}");
        println!(
            "{what}: {:?}, stages equal the model's, pixels cpu's",
            f.key
        );
    }

    /// Instance counts 1 to 5 and 2^k, 2^k + 1 for k = 4 and 8, over a box
    /// of 3 × 1 tiles (2 column bits, so that `tx` is not always 0 and sits
    /// below bit 63), without and with a clip group.
    fn instances() {
        let mut r = MetalRenderer::new().expect("a Metal device");
        let counts = [1, 2, 3, 4, 5, 16, 17, 256, 257];
        let bits = [0, 1, 2, 2, 3, 4, 5, 8, 9];
        for clip in [false, true] {
            for (n, b) in counts.into_iter().zip(bits) {
                let f = width_frame(3, 1, n, clip);
                assert_eq!(f.key.instance_bits(), b, "{}: instance bits", f.what);
                assert_eq!(f.key.slot_bits(), u32::from(clip), "{}: slot bits", f.what);
                check(&mut r, &f);
            }
        }
    }

    /// Boxes of 1 × 1, 1 × 2, 2 × 1, 2^k × 1, (2^k + 1) × 1 tiles and their
    /// transposes for k = 4 and 8, with one instance (instance bits 0) and
    /// three, without and with a clip group.
    fn boxes() {
        let mut r = MetalRenderer::new().expect("a Metal device");
        let sides = [(1, 0), (2, 1), (16, 4), (17, 5), (256, 8), (257, 9)];
        for (clip, instances) in [false, true].into_iter().flat_map(|c| [(c, 1), (c, 3)]) {
            check(&mut r, &width_frame(1, 1, instances, clip));
            for (n, b) in sides.into_iter().skip(1) {
                let wide = width_frame(n, 1, instances, clip);
                assert_eq!(
                    (wide.key.column_bits(), wide.key.row_bits()),
                    (b, 0),
                    "{}: column and row bits",
                    wide.what
                );
                check(&mut r, &wide);
                let tall = width_frame(1, n, instances, clip);
                assert_eq!(
                    (tall.key.column_bits(), tall.key.row_bits()),
                    (0, b),
                    "{}: column and row bits",
                    tall.what
                );
                check(&mut r, &tall);
            }
        }
    }
}
