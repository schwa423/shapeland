// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `metal`'s images (design/024, sections 2 and 3), as cases of the GPU
//! harness (`harness`, described in `gpu.rs`): each in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! Most cases drive `metal` and `cpu` with the same calls (`World`) and
//! compare every picture of `metal`'s with `cpu`'s, and with the texels
//! that SPEC's formulas give for the bytes written (`image_cases`). `cpu`
//! draws images from step i3 on; until then these cases fail there.
//!
//! Work in flight is had in two ways. `ImageHooks::hold_images` makes every
//! image count as named by a running command buffer, without a race. And a
//! long frame F, a large surface under several hundred rasters, runs while
//! the CPU goes on; such a case is repeated, and counts how often F was
//! seen running after the call it is about, so that it cannot pass without
//! having shown anything.

mod harness;
mod image_cases;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const TIMEOUT: Duration = Duration::from_secs(3 * 60);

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

macro_rules! cases {
    ($($(#[$doc:meta])* $name:ident;)*) => {
        $($(#[$doc])*
        #[test]
        fn $name() {
            run_in_child(concat!("image_pool/", stringify!($name)), TIMEOUT);
        })*
    };
}

cases! {
    /// Each write path gives the image `cpu` has: in place, staged, a
    /// render into the image, and a pass.
    ///
    /// Mutations: a staged coverage row's destination without its stride;
    /// a render into an image that starts at the pool's first word.
    write_paths;
    /// An image at each m, both kinds, painted opaque and not, from an inner
    /// source rectangle, at negative origins, over a background and under
    /// part damage.
    enlargements;
    /// Two overlapping writes and one apart, staged behind a held slot:
    /// one dispatch, in call order. A render between two writes shows the
    /// first and not the second.
    ///
    /// Mutations: the pending words applied in the reverse order; a write
    /// made in place while another is pending; the uploads encoded after
    /// the frame's stages.
    staged_overlapping;
    /// Writes to an image that a running frame draws: the frame shows the
    /// old texels, the next one the new.
    ///
    /// Mutation: every write made in place.
    behind_a_frame;
    /// While a frame that draws one image runs, a write to another is made
    /// in place (O3).
    ///
    /// Mutation: a write staged while any command buffer runs.
    unnamed_images_are_written_in_place;
    /// Growth between two uploads and before a new image, with a frame in
    /// flight: images keep their words and texels, the new ones are zero,
    /// a range freed meanwhile is not given out, one copy is made.
    ///
    /// Mutations: the CPU's copy of the pool made at once; an upload made
    /// in place while the copy is pending; the copy encoded after the
    /// uploads; the freed range given out before the copy completed.
    growth;
    /// Two growths before any command buffer, an image released between
    /// them: one copy, and every image as it was.
    growth_twice;
    /// While the command buffer with the growth copy runs, every image that
    /// the copy moves is busy, not only those the command buffer names: a
    /// write to another is staged, and the range of another one released
    /// is not given out.
    ///
    /// Mutation: only the images named get the command buffer's value.
    while_the_copy_runs;
    /// Release with a frame, a render into the image and a pass in flight,
    /// and with uploads pending.
    ///
    /// Mutation: the range reused at once.
    release;
    /// An id is never used again, and after its release is unknown to
    /// every call.
    ids;
    /// The largest images R7 allows, and one texel more.
    limits;
    /// `image_pass`: what a region is, a pass that reads, that writes, and
    /// that does both to one image; uploads at its head; its errors; a pass
    /// dropped commits nothing and leaves uploads and a growth pending.
    passes;
    /// A pass queued behind a running frame has a value of its own: until
    /// it completes, a write to an image it writes is staged, and the range
    /// of one that it reads, released, is not given out.
    ///
    /// Mutation: a pass's images keep the value they had.
    a_pass_behind_a_frame;
    /// Frames in flight that each rewrite one image, by a write and by a
    /// render into it: each shows its own.
    frames_that_rewrite_one_image;
    /// Seeded sequences of every call, from a pool of a few hundred words,
    /// each picture `cpu`'s.
    random;
    /// The order of a refused render into an image's errors: a ruling the
    /// owner has not seen (`image_cases::into_error_order`).
    into_errors;
    /// A frame without paints encodes what a renderer without images
    /// encodes, also while uploads and a growth copy are pending, and
    /// leaves them pending.
    ///
    /// Mutation: the uploads or the copy at the head of any next command
    /// buffer.
    plain_frames;
    /// Prediction 5: the dispatches of a frame do not depend on how many
    /// images, painted instances or written rectangles it has: a plain
    /// frame's, one for uploads and one for a growth copy.
    ///
    /// Mutation: an upload dispatch per image.
    prediction_5_dispatches;
    /// Prediction 6: a frame that makes one image by a render, with nothing
    /// in flight, blocks on nothing and reads no pixel back.
    prediction_6_no_wait;
    /// Prediction 7: in a stream of frames that each make k images by
    /// renders, the median frame waits, and at most k times when the CPU
    /// issues a frame only once the GPU has run the images of the last
    /// one. Issued back to back, each of the frame's k + 1 renders may
    /// wait once: the prediction does not hold there at k = 1.
    prediction_7_streams;
    /// Prediction 7's other side: in the same stream with its k images made
    /// by passes, k = 1 and 2, a pass waits for nothing and takes no frame
    /// slot, so a frame waits at most once at either k, and never when the
    /// CPU issues it only once the GPU has run the passes of the last one.
    ///
    /// Mutations: a pass that takes a frame slot; a pass that waits for the
    /// frame before it.
    prediction_7_passes;
}

#[cfg(target_os = "macos")]
mod cases {
    use std::ops::Range;
    use std::time::{Duration, Instant};

    use objc2::msg_send;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use spinext_core::{
        Color, Error, FillRule, Frame, ImageDesc, ImageId, ImageKind, Paint, RasterId, Rect,
        Renderer, SurfaceSize, Target, TexelRect, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::{
        Buffer, CommandBuffer, MTLCreateSystemDefaultDevice, read_shared, shared_buffer, tally,
    };
    use spinext_metal::model::image::COLOR_ALIGN;
    use spinext_metal::renderer::testing::{Hooks, ImageHooks, record, take_recording};
    use spinext_metal::renderer::{InPlace, MetalRenderer, SLOTS};
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::image_scene::{ImageContent, random_write_rect};
    use spinext_testkit::rng::Rng;

    use super::harness::{NO_DEVICE, PASSED};
    use super::image_cases::{
        cover, desc, expect_image, into_error_order, painted_frame, painted_target, whole,
        zero_image,
    };
    use super::stage_check::{fill, instance, rect};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case.strip_prefix("image_pool/").unwrap_or("") {
            "write_paths" => write_paths(),
            "enlargements" => enlargements(),
            "staged_overlapping" => staged_overlapping(),
            "behind_a_frame" => behind_a_frame(),
            "unnamed_images_are_written_in_place" => unnamed_in_place(),
            "growth" => growth(),
            "growth_twice" => growth_twice(),
            "while_the_copy_runs" => while_the_copy_runs(),
            "release" => release(),
            "ids" => ids(),
            "limits" => limits(),
            "passes" => passes(),
            "a_pass_behind_a_frame" => pass_behind_a_frame(),
            "frames_that_rewrite_one_image" => rewrites(),
            "random" => random(),
            "into_errors" => into_error_order(&mut fresh()),
            "plain_frames" => plain_frames(),
            "prediction_5_dispatches" => dispatches(),
            "prediction_6_no_wait" => no_wait(),
            "prediction_7_streams" => streams(),
            "prediction_7_passes" => streams_of_passes(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    const BACKGROUND: Color = Color::new(10, 20, 30, 255);
    const T16: TileSize = TileSize::T16;
    /// F's surface.
    const BIG: SurfaceSize = SurfaceSize::new(2048, 2048);
    /// The repetitions of a case that needs F running.
    const REPS: usize = 4;

    fn fresh() -> MetalRenderer {
        MetalRenderer::new().expect("a Metal device")
    }

    fn unknown(image: ImageId, paint: Option<usize>) -> Error {
        Error::UnknownImage { image, paint }
    }

    // ------------------------------------------------------------- World

    /// What an image is, and whether the paints of it are opaque.
    type Drawn = (ImageDesc, bool);

    /// An image held by both renderers, what it holds, and whether the
    /// paints of it are opaque.
    struct Held {
        metal: ImageId,
        cpu: ImageId,
        content: ImageContent,
        opaque: bool,
    }

    /// `metal` and `cpu` after the same calls.
    struct World {
        r: MetalRenderer,
        cpu: CpuRenderer,
        cover: RasterId,
        cpu_cover: RasterId,
        /// F's raster, `metal`'s only.
        x: RasterId,
        rng: Rng,
    }

    impl World {
        fn new(seed: u64) -> Self {
            Self::on(fresh(), seed)
        }

        fn with_pool(words: u32, seed: u64) -> Self {
            let mut r = fresh();
            r.force_image_pool(words);
            Self::on(r, seed)
        }

        fn on(mut r: MetalRenderer, seed: u64) -> Self {
            let mut cpu = CpuRenderer::new();
            let x = r.rasterize(&fill(rect(0, 0, 160, 160), FillRule::NonZero));
            Self {
                cover: cover(&mut r),
                cpu_cover: cover(&mut cpu),
                x: x.expect("rasterize"),
                r,
                cpu,
                rng: Rng::new(seed),
            }
        }

        fn create(&mut self, (desc, opaque): Drawn) -> Held {
            Held {
                metal: self.r.create_image(desc).expect("metal makes an image"),
                cpu: self.cpu.create_image(desc).expect("cpu makes an image"),
                content: zero_image(desc),
                opaque,
            }
        }

        fn write(&mut self, h: &mut Held, rect: TexelRect, bytes: &[u8]) {
            self.r
                .write_image(h.metal, rect, bytes)
                .expect("metal's write");
            self.cpu
                .write_image(h.cpu, rect, bytes)
                .expect("cpu's write");
            h.content.write(rect, bytes);
        }

        fn random_bytes(&mut self, d: ImageDesc, r: TexelRect) -> Vec<u8> {
            let n = (r.u1 - r.u0) as usize * (r.v1 - r.v0) as usize * d.kind.texel_bytes();
            (0..n).map(|_| self.rng.next_u64() as u8).collect()
        }

        /// Writes seeded bytes to `rect` of `h`.
        fn scribble(&mut self, h: &mut Held, rect: TexelRect) {
            let bytes = self.random_bytes(h.content.desc, rect);
            self.write(h, rect, &bytes);
        }

        /// Writes seeded bytes to all of `h`.
        fn fill(&mut self, h: &mut Held) {
            self.scribble(h, TexelRect::of_image(h.content.desc));
        }

        /// A new image with seeded bytes.
        fn filled(&mut self, drawn: Drawn) -> Held {
            let mut h = self.create(drawn);
            self.fill(&mut h);
            h
        }

        fn release(&mut self, h: &Held) {
            self.r.release_image(h.metal).expect("metal's release");
            self.cpu.release_image(h.cpu).expect("cpu's release");
        }

        /// `h` drawn alone by both renderers holds `h.content`.
        #[track_caller]
        fn show(&mut self, what: &str, h: &Held) {
            expect_image(what, &mut self.r, self.cover, h.metal, h.opaque, &h.content);
            let what = format!("{what} (cpu)");
            expect_image(
                &what,
                &mut self.cpu,
                self.cpu_cover,
                h.cpu,
                h.opaque,
                &h.content,
            );
        }

        /// A frame of `size` that draws `images` one after another along
        /// the diagonal, enlarged by turns; `metal`'s and `cpu`'s.
        fn frames(&self, size: SurfaceSize, images: &[&Held]) -> [Frame; 2] {
            [true, false].map(|metal| {
                let mut f = Frame::new(size, BACKGROUND);
                f.damage = vec![Rect::of_surface(size)];
                for (k, h) in images.iter().enumerate() {
                    let raster = if metal { self.cover } else { self.cpu_cover };
                    let color = Color::new(200, 90, 10, 240);
                    f.instances
                        .push(whole(raster, color, 255 - 20 * (k % 5) as u8));
                    f.paints.push(Paint {
                        instance: k as u32,
                        image: if metal { h.metal } else { h.cpu },
                        source: TexelRect::of_image(h.content.desc),
                        ax: 11 * k as i32 - 3,
                        ay: 7 * k as i32 - 2,
                        m: (k % 3) as u8,
                        opaque: h.opaque,
                    });
                }
                f
            })
        }

        /// Renders such a frame in place, without a wait, and returns its
        /// token and the pixels `cpu` gives now. Surfaces of unlike sizes
        /// have targets of their own.
        fn issue(&mut self, size: SurfaceSize, images: &[&Held]) -> (InPlace, Target) {
            let [f, cpu_f] = self.frames(size, images);
            let token = self.r.render_in_place(&f, T16, &f.damage.clone());
            let mut want = Target::new(size);
            self.cpu.render(&cpu_f, T16, &mut want).expect("cpu render");
            (token.expect("metal render"), want)
        }

        /// F: [`BIG`] under the raster X in 576 places, `images` drawn over
        /// it a pixel a texel at [`corner`]s by opaque paints. Not waited
        /// for.
        fn long(&mut self, size: SurfaceSize, images: &[&Held]) -> InPlace {
            let mut f = Frame::new(size, BACKGROUND);
            for layer in 0..4 {
                for k in 0..144 {
                    let (dx, dy) = (k % 12 * 170 + layer * 7, k / 12 * 170 + layer * 5);
                    let color = Color::new(230, 40, 160, 255);
                    f.instances.push(instance(self.x, dx, dy, color, 0));
                }
            }
            for (k, h) in images.iter().enumerate() {
                assert!(h.opaque, "F's images hide what they cover");
                f.instances.push(whole(self.cover, Color::WHITE, 255));
                let (ax, ay) = corner(k);
                f.paints.push(Paint {
                    instance: f.instances.len() as u32 - 1,
                    image: h.metal,
                    source: TexelRect::of_image(h.content.desc),
                    ax,
                    ay,
                    m: 0,
                    opaque: h.opaque,
                });
            }
            self.r
                .render_in_place(&f, T16, &[Rect::of_surface(size)])
                .expect("F renders")
        }

        /// Renders a frame of `images` into `into`, in both, as
        /// `render_to_image` does it and as a render and a write do.
        fn render_into(&mut self, into: &mut Held, images: &[&Held], damage: &[Rect]) {
            let d = into.content.desc;
            let size = SurfaceSize::new(d.width, d.height);
            let [f, mut cpu_f] = self.frames(size, images);
            let _token = self
                .r
                .render_to_image(&f, TileSize::T8, damage, into.metal)
                .expect("the render into an image");
            cpu_f.damage = damage.to_vec();
            let mut t = Target::from_bytes(size, into.content.texels.to_vec());
            self.cpu
                .render(&cpu_f, TileSize::T8, &mut t)
                .expect("cpu render");
            let all = TexelRect::of_image(d);
            self.cpu
                .write_image(into.cpu, all, t.as_bytes())
                .expect("cpu's write");
            into.content = ImageContent::new(d, t.into_bytes());
        }

        /// Waits until nothing is in flight.
        fn settle(&mut self, token: InPlace) {
            token.wait();
        }
    }

    /// Where image `k` of [`World::long`] lies.
    fn corner(k: usize) -> (i32, i32) {
        (100 + 300 * k as i32, 1500)
    }

    /// F's pixels of its image `k`, which it paints opaque, are `content`.
    #[track_caller]
    fn assert_drawn(what: &str, token: &InPlace, k: usize, content: &ImageContent) {
        let pixels = token.pixels();
        let ((ax, ay), w) = (corner(k), token.size().width as usize);
        for v in 0..content.desc.height {
            for u in 0..content.desc.width {
                let at = 4 * ((ay as usize + v as usize) * w + ax as usize + u as usize);
                let t = content.texel(u, v);
                let want = [t[0], t[1], t[2], 255];
                assert_eq!(
                    pixels[at..at + 4],
                    want,
                    "{what}: image {k}, texel ({u}, {v})"
                );
            }
        }
    }

    #[track_caller]
    fn assert_pixels(what: &str, token: &InPlace, want: &Target) {
        let got = Target::from_bytes(token.size(), token.pixels());
        let cmp = compare_exact(&got, want);
        assert!(cmp.equal(), "{what}: differs from cpu: {cmp}");
    }

    fn color(w: u32, h: u32) -> Drawn {
        (desc(w, h, ImageKind::Color), false)
    }

    fn opaque(w: u32, h: u32) -> Drawn {
        (desc(w, h, ImageKind::Color), true)
    }

    fn coverage(w: u32, h: u32) -> Drawn {
        (desc(w, h, ImageKind::Coverage), false)
    }

    fn all(h: &Held) -> TexelRect {
        TexelRect::of_image(h.content.desc)
    }

    fn overlap(a: &Range<u32>, b: &Range<u32>) -> bool {
        a.start < b.end && b.start < a.end
    }

    /// Copies `bytes` from one buffer to another in a blit encoder of `cb`,
    /// as a caller's pass may.
    fn blit(
        cb: &CommandBuffer,
        (from, at): (&Buffer, usize),
        (to, to_at): (&Buffer, usize),
        n: usize,
    ) {
        // SAFETY: `MTLCommandBuffer`'s and `MTLBlitCommandEncoder`'s methods
        // of these names, with the argument types Metal declares; the
        // ranges are inside the buffers and do not overlap, and the encoder
        // is ended before the pass is committed.
        unsafe {
            let encoder: Retained<AnyObject> = msg_send![cb, blitCommandEncoder];
            let () = msg_send![
                &*encoder,
                copyFromBuffer: from,
                sourceOffset: at,
                toBuffer: to,
                destinationOffset: to_at,
                size: n
            ];
            let () = msg_send![&*encoder, endEncoding];
        }
    }

    // ------------------------------------------------------- write paths

    fn write_paths() {
        let mut w = World::new(0x1AA_0090);
        for drawn in [
            color(21, 13),
            opaque(64, 64),
            coverage(23, 9),
            coverage(4, 1),
        ] {
            let (d, _) = drawn;
            let what = format!("{drawn:?}");
            let mut h = w.create(drawn);
            w.show(&format!("{what}, new"), &h);
            // In place: nothing is in flight.
            let before = w.r.image_log();
            w.fill(&mut h);
            let rect = random_write_rect(&mut w.rng, d);
            w.scribble(&mut h, rect);
            let log = w.r.image_log();
            assert_eq!(log.in_place - before.in_place, 2, "{what}: {log:?}");
            assert_eq!(log.staged, before.staged, "{what}: {log:?}");
            w.show(&format!("{what}, written in place"), &h);
            // Staged.
            w.r.hold_images(true);
            let rect = random_write_rect(&mut w.rng, d);
            w.scribble(&mut h, rect);
            w.r.hold_images(false);
            let log = w.r.image_log();
            assert_eq!(log.staged, before.staged + 1, "{what}: {log:?}");
            w.show(&format!("{what}, staged"), &h);
            assert_eq!(
                w.r.image_log().upload_dispatches,
                before.upload_dispatches + 1,
                "{what}"
            );
            // A render into it.
            if d.kind == ImageKind::Color {
                let other = w.filled(coverage(12, 10));
                let second = w.filled(color(7, 5));
                let part = Rect::new(3, 2, 9, 5);
                for damage in [Rect::of_surface(SurfaceSize::new(d.width, d.height)), part] {
                    w.render_into(&mut h, &[&other, &second], &[damage]);
                    w.show(&format!("{what}, rendered into, {damage:?}"), &h);
                }
                w.release(&other);
                w.release(&second);
            }
            // A pass.
            let rect = all(&h);
            let bytes = w.random_bytes(d, rect);
            pass_write(&mut w, &mut h, &bytes);
            w.show(&format!("{what}, written by a pass"), &h);
        }
    }

    /// Writes all of `h` from a buffer of the caller's in a pass, and by a
    /// write on `cpu`.
    fn pass_write(w: &mut World, h: &mut Held, bytes: &[u8]) {
        let d = h.content.desc;
        let from = shared_buffer(w.r.device(), bytes);
        let pass = w.r.image_pass(&[], &[h.metal]).expect("an image held");
        let region = pass.region(h.metal).expect("an image of the pass");
        let row = d.width as usize * d.kind.texel_bytes();
        for v in 0..d.height as usize {
            let to = (&*region.buffer, region.offset + v * region.row_bytes);
            // Blits of a multiple of four bytes: a coverage row's last word
            // is the image's own.
            let n = row.next_multiple_of(4);
            if n == row {
                blit(pass.command_buffer(), (&from, v * row), to, n);
            } else {
                let mut padded = bytes[v * row..(v + 1) * row].to_vec();
                padded.resize(n, 0);
                let line = shared_buffer(&device(), &padded);
                blit(pass.command_buffer(), (&line, 0), to, n);
            }
        }
        let _value = pass.commit();
        w.cpu
            .write_image(h.cpu, all(h), bytes)
            .expect("cpu's write");
        h.content.write(TexelRect::of_image(d), bytes);
    }

    fn device() -> Retained<spinext_metal::metal::Device> {
        MTLCreateSystemDefaultDevice().expect("a Metal device")
    }

    /// The bytes of `h`'s rows, read by a pass that copies them out.
    fn pass_read(w: &mut World, h: &Held) -> Vec<u8> {
        let d = h.content.desc;
        let pass = w.r.image_pass(&[h.metal], &[]).expect("an image held");
        let region = pass.region(h.metal).expect("an image of the pass");
        let bytes = region.row_bytes * d.height as usize;
        let out = shared_buffer(&device(), &vec![0xEE; bytes]);
        blit(
            pass.command_buffer(),
            (&region.buffer, region.offset),
            (&out, 0),
            bytes,
        );
        let value = pass.commit();
        w.r.wait_until(value);
        assert!(w.r.completed() >= value);
        // SAFETY: shared storage, and the only command buffer that writes
        // it has completed.
        let padded = unsafe { read_shared(&out) };
        let row = d.width as usize * d.kind.texel_bytes();
        padded
            .chunks(region.row_bytes)
            .flat_map(|r| &r[..row])
            .copied()
            .collect()
    }

    fn enlargements() {
        let mut w = World::new(0x1AA_0091);
        let size = SurfaceSize::new(90, 70);
        for m in 0..=8u8 {
            for drawn in [color(13, 11), opaque(9, 14), coverage(17, 6)] {
                let (d, _) = drawn;
                let what = format!("m = {m}, {drawn:?}");
                let h = w.filled(drawn);
                let s = 1i32 << m;
                for (source, ax, ay) in [
                    (TexelRect::of_image(d), -3 * s - 1, -2 * s + 1),
                    (TexelRect::new(2, 1, 8, 5), 40 - 3 * s, 33 - 2 * s),
                    (TexelRect::new(5, 3, 6, 4), 20, 17),
                ] {
                    let paint = Paint {
                        instance: 0,
                        image: h.metal,
                        source,
                        ax,
                        ay,
                        m,
                        opaque: h.opaque,
                    };
                    let how = (Color::new(120, 60, 200, 210), 190);
                    let want = painted_target(size, BACKGROUND, how, &paint, &h.content);
                    let f = painted_frame(size, BACKGROUND, w.cover, how, paint);
                    let cpu_paint = Paint {
                        image: h.cpu,
                        ..paint
                    };
                    let cpu_f = painted_frame(size, BACKGROUND, w.cpu_cover, how, cpu_paint);
                    for tile in TileSize::ALL {
                        let mut got = Target::new(size);
                        w.r.render(&f, tile, &mut got).expect("metal render");
                        let cmp = compare_exact(&got, &want);
                        assert!(cmp.equal(), "{what}, T{}: {paint:?}: {cmp}", tile.pixels());
                    }
                    let mut got = Target::new(size);
                    w.cpu.render(&cpu_f, T16, &mut got).expect("cpu render");
                    let cmp = compare_exact(&got, &want);
                    assert!(cmp.equal(), "{what}, cpu: {paint:?}: {cmp}");
                    // A part of the pixels, drawn onto the finished picture
                    // of another image, is that part of the full render.
                    let mut part = f.clone();
                    part.damage = vec![Rect::new(17, 9, 55, 41)];
                    let mut got = want.clone();
                    w.r.render(&part, TileSize::T4, &mut got)
                        .expect("metal render");
                    let cmp = compare_exact(&got, &want);
                    assert!(cmp.equal(), "{what}, in part: {cmp}");
                }
                w.release(&h);
            }
        }
    }

    // ------------------------------------------------------------ order

    fn staged_overlapping() {
        for d in [color(33, 20), coverage(40, 20)] {
            let what = format!("{d:?}");
            let mut w = World::new(0x1AA_0092);
            let mut a = w.filled(d);
            let mut b = w.filled(d);
            let c = w.filled(color(5, 5));
            let size = SurfaceSize::new(80, 60);
            w.r.hold_images(true);
            let before = w.r.image_log();
            w.scribble(&mut a, TexelRect::new(4, 2, 24, 15));
            w.scribble(&mut a, TexelRect::new(12, 8, 32, 19));
            w.scribble(&mut b, TexelRect::new(0, 0, 8, 3));
            let (first, first_want) = w.issue(size, &[&a, &b, &c]);
            let log = w.r.image_log();
            assert_eq!(log.in_place, before.in_place, "{what}: {log:?}");
            assert_eq!(log.staged, before.staged + 3, "{what}: {log:?}");
            assert_eq!(
                log.upload_dispatches,
                before.upload_dispatches + 1,
                "{what}"
            );
            // Over both, after the frame was issued.
            w.scribble(&mut a, TexelRect::new(8, 5, 28, 12));
            let (second, second_want) = w.issue(SurfaceSize::new(80, 61), &[&a, &b, &c]);
            // A frame that draws another image leaves them pending.
            w.scribble(&mut a, TexelRect::new(0, 0, 4, 20));
            w.scribble(&mut a, TexelRect::new(0, 3, 8, 4));
            let (third, third_want) = w.issue(SurfaceSize::new(80, 62), &[&c]);
            let log = w.r.image_log();
            assert_eq!(
                log.upload_dispatches,
                before.upload_dispatches + 2,
                "{what}"
            );
            assert_pixels(
                &format!("{what}, before the third write"),
                &first,
                &first_want,
            );
            assert_pixels(&format!("{what}, after it"), &second, &second_want);
            assert_pixels(&format!("{what}, another image"), &third, &third_want);
            w.show(&format!("{what}, first image"), &a);
            w.show(&format!("{what}, second image"), &b);
            // Nothing runs any more, but an upload is pending: a write over
            // it is staged behind it.
            w.scribble(&mut a, TexelRect::new(0, 0, 16, 9));
            w.r.hold_images(false);
            let before = w.r.image_log();
            w.scribble(&mut a, TexelRect::new(4, 2, 24, 5));
            let log = w.r.image_log();
            assert_eq!(log.staged, before.staged + 1, "{what}: {log:?}");
            assert_eq!(log.in_place, before.in_place, "{what}: {log:?}");
            w.show(&format!("{what}, held no more"), &a);
        }
    }

    fn behind_a_frame() {
        let mut running = 0;
        for rep in 0..REPS {
            let what = format!("repetition {rep}");
            let mut w = World::new(0x1AA_0093 + rep as u64);
            let mut a = w.filled(opaque(40, 30));
            let old = a.content.clone();
            let f = w.long(BIG, &[&a]);
            let before = w.r.image_log();
            w.scribble(&mut a, TexelRect::new(0, 0, 30, 20));
            w.scribble(&mut a, TexelRect::new(10, 10, 40, 30));
            let in_flight = !f.is_complete();
            running += usize::from(in_flight);
            if in_flight {
                let log = w.r.image_log();
                assert_eq!(log.staged, before.staged + 2, "{what}: {log:?}");
            }
            let (g, want) = w.issue(SurfaceSize::new(70, 50), &[&a]);
            assert_drawn(&format!("{what}, F"), &f, 0, &old);
            assert_pixels(&format!("{what}, G"), &g, &want);
            w.show(&what, &a);
        }
        println!("F ran on after the writes in {running} of {REPS}");
        assert!(running > 0, "F never outlasted the writes");
    }

    fn unnamed_in_place() {
        let mut running = 0;
        for rep in 0..REPS {
            let what = format!("repetition {rep}");
            let mut w = World::new(0x1AA_0094 + rep as u64);
            let a = w.filled(opaque(16, 16));
            let mut b = w.filled(color(16, 16));
            let f = w.long(BIG, &[&a]);
            let before = w.r.image_log();
            w.fill(&mut b);
            running += usize::from(!f.is_complete());
            let log = w.r.image_log();
            assert_eq!(log.in_place, before.in_place + 1, "{what}: {log:?}");
            assert_eq!(log.staged, before.staged, "{what}: {log:?}");
            w.show(&what, &b);
            assert_drawn(&what, &f, 0, &a.content);
        }
        println!("F ran on after the write in {running} of {REPS}");
        assert!(running > 0, "F never outlasted the write");
    }

    // ----------------------------------------------------------- growth

    fn words(w: &World, h: &Held) -> Range<u32> {
        w.r.image_words(h.metal).expect("an image held")
    }

    fn growth() {
        let mut running = 0;
        for rep in 0..REPS {
            let what = format!("repetition {rep}");
            let mut w = World::with_pool(4096, 0x1AA_0095 + rep as u64);
            assert_eq!(w.r.image_log().pool_words, 4096, "{what}");
            let mut a = w.filled(opaque(40, 30));
            let mut b = w.filled(coverage(50, 20));
            let freed = w.filled(color(32, 32));
            let old = a.content.clone();
            let before = [words(&w, &a), words(&w, &b)];
            let freed_words = words(&w, &freed);
            let log = w.r.image_log();
            assert_eq!((log.grows, log.copy_dispatches), (0, 0), "{what}: {log:?}");

            // F draws A; A is written, the pool grows, A is written again.
            let f = w.long(BIG, &[&a]);
            w.scribble(&mut a, TexelRect::new(0, 0, 30, 20));
            let new = w.create(color(90, 60));
            running += usize::from(!f.is_complete());
            let log = w.r.image_log();
            assert_eq!((log.grows, log.copy_dispatches), (1, 0), "{what}: {log:?}");
            assert!(log.pool_words >= 4096 + 5400, "{what}: {log:?}");
            // From here every write waits for the copy.
            w.scribble(&mut a, TexelRect::new(20, 10, 40, 30));
            w.scribble(&mut b, TexelRect::new(4, 3, 50, 9));
            let staged = w.r.image_log();
            assert_eq!(staged.in_place, log.in_place, "{what}: {staged:?}");
            assert_eq!(staged.staged, log.staged + 2, "{what}: {staged:?}");
            // A range freed now is not given out before the copy is done.
            w.release(&freed);
            let after = w.create(color(32, 32));
            let after_words = words(&w, &after);
            assert!(
                !overlap(&after_words, &freed_words),
                "{what}: {after_words:?}"
            );
            assert_eq!([words(&w, &a), words(&w, &b)], before, "{what}: bases");

            let (g, want) = w.issue(SurfaceSize::new(120, 90), &[&a, &b, &new, &after]);
            let log = w.r.image_log();
            assert_eq!(log.copy_dispatches, 1, "{what}: {log:?}");
            assert_eq!(
                log.upload_dispatches,
                staged.upload_dispatches + 1,
                "{what}"
            );
            assert_drawn(&format!("{what}, F"), &f, 0, &old);
            assert_pixels(&format!("{what}, G"), &g, &want);
            for (name, h) in [("A", &a), ("B", &b), ("new", &new), ("after", &after)] {
                w.show(&format!("{what}, {name}"), h);
            }
            // Everything has completed: the range is free, and what was in
            // it does not show.
            let again = w.create(color(32, 32));
            assert_eq!(words(&w, &again), freed_words, "{what}: first fit");
            w.show(&format!("{what}, a range used again"), &again);
            let log = w.r.image_log();
            assert_eq!((log.grows, log.copy_dispatches), (1, 1), "{what}: {log:?}");
        }
        println!("F ran on after the growth in {running} of {REPS}");
        assert!(running > 0, "F never outlasted the growth");
    }

    fn growth_twice() {
        let mut w = World::with_pool(1024, 0x1AA_0096);
        let mut held = vec![w.filled(color(20, 20)), w.filled(coverage(30, 30))];
        let released = w.filled(color(8, 8));
        held.push(w.create(color(40, 40)));
        w.scribble(&mut held[2], TexelRect::new(5, 5, 35, 22));
        w.scribble(&mut held[0], TexelRect::new(1, 1, 19, 4));
        w.release(&released);
        held.push(w.create(color(200, 100)));
        w.scribble(&mut held[3], TexelRect::new(0, 90, 200, 100));
        w.scribble(&mut held[1], TexelRect::new(8, 2, 16, 29));
        let log = w.r.image_log();
        assert_eq!((log.grows, log.copy_dispatches), (2, 0), "{log:?}");
        // A frame that draws one image is enough for the copy; the other
        // images' uploads stay pending.
        let (token, want) = w.issue(SurfaceSize::new(60, 60), &[&held[0]]);
        let log = w.r.image_log();
        assert_eq!((log.grows, log.copy_dispatches), (2, 1), "{log:?}");
        assert_pixels("the first frame after two growths", &token, &want);
        for (k, h) in held.iter().enumerate() {
            w.show(&format!("image {k}"), h);
        }
        assert_eq!(w.r.image_log().copy_dispatches, 1);
    }

    fn while_the_copy_runs() {
        let mut running = 0;
        for rep in 0..REPS {
            let what = format!("repetition {rep}");
            let mut w = World::with_pool(4096, 0x1AA_00B8 + rep as u64);
            let a = w.filled(opaque(24, 24));
            let mut b = w.filled(color(30, 30));
            let c = w.filled(color(32, 32));
            let freed = words(&w, &c);
            let large = w.create(color(90, 60));
            let before = w.r.image_log();
            assert_eq!(
                (before.grows, before.copy_dispatches),
                (1, 0),
                "{what}: {before:?}"
            );
            // The copy is at F's head; F names A only.
            let f = w.long(BIG, &[&a]);
            assert_eq!(w.r.image_log().copy_dispatches, 1, "{what}");
            w.scribble(&mut b, TexelRect::new(3, 3, 25, 28));
            w.release(&c);
            let next = w.create(color(32, 32));
            if !f.is_complete() {
                running += 1;
                let log = w.r.image_log();
                assert_eq!(log.staged, before.staged + 1, "{what}: {log:?}");
                assert_eq!(log.in_place, before.in_place, "{what}: {log:?}");
                assert!(!overlap(&words(&w, &next), &freed), "{what}");
            }
            assert_drawn(&what, &f, 0, &a.content);
            for (name, h) in [("A", &a), ("B", &b), ("large", &large), ("next", &next)] {
                w.show(&format!("{what}, {name}"), h);
            }
        }
        println!("F ran on after the write and the release in {running} of {REPS}");
        assert!(running > 0, "F never outlasted them");
    }

    // ---------------------------------------------------------- release

    fn release() {
        // Under a frame, a render into the image, and a pass, held so that
        // the test decides when they count as complete.
        let mut w = World::with_pool(1 << 14, 0x1AA_0097);
        let d = opaque(24, 24);
        for user in ["a frame", "a render into it", "a pass"] {
            let h = &mut w.filled(d);
            w.r.hold_images(true);
            let old = words(&w, h);
            let (token, want) = match user {
                "a frame" => w.issue(SurfaceSize::new(50, 40), &[h]),
                "a render into it" => {
                    let other = w.filled(color(6, 6));
                    w.render_into(h, &[&other], &[Rect::new(0, 0, 24, 24)]);
                    w.issue(SurfaceSize::new(50, 40), &[&other])
                }
                _ => {
                    let bytes = vec![77; 4 * 24 * 24];
                    pass_write(&mut w, h, &bytes);
                    w.issue(SurfaceSize::new(50, 40), &[])
                }
            };
            w.release(h);
            assert_eq!(w.r.image_words(h.metal), None, "{user}");
            let next = w.create(d);
            assert!(
                !overlap(&words(&w, &next), &old),
                "{user}: reused while held"
            );
            w.show(&format!("{user}: the next image"), &next);
            assert_pixels(user, &token, &want);
            w.r.hold_images(false);
            let again = w.create(d);
            assert_eq!(words(&w, &again), old, "{user}: reused");
            w.show(&format!("{user}: a range used again"), &again);
            w.release(&next);
            w.release(&again);
        }
        // Under a frame that runs.
        let mut running = 0;
        for rep in 0..REPS {
            let a = w.filled(d);
            let old = words(&w, &a);
            let f = w.long(BIG, &[&a]);
            w.release(&a);
            let next = w.filled(d);
            if !f.is_complete() {
                running += 1;
                assert!(!overlap(&words(&w, &next), &old), "repetition {rep}");
            }
            assert_drawn(&format!("repetition {rep}"), &f, 0, &a.content);
            w.show(&format!("repetition {rep}: the next image"), &next);
            w.release(&next);
        }
        println!("F ran on after the release in {running} of {REPS}");
        assert!(running > 0, "F never outlasted the release");
        // With uploads pending: they are dropped, and the image that gets
        // the words is zero.
        w.r.hold_images(true);
        let mut a = w.filled(d);
        w.scribble(&mut a, TexelRect::new(1, 1, 9, 9));
        w.release(&a);
        w.r.hold_images(false);
        let before = w.r.image_log();
        let next = w.create(d);
        let (token, want) = w.issue(SurfaceSize::new(30, 30), &[&next]);
        let log = w.r.image_log();
        assert_eq!(log.upload_dispatches, before.upload_dispatches, "{log:?}");
        assert_pixels("a released image's uploads", &token, &want);
    }

    fn ids() {
        let mut w = World::new(0x1AA_0098);
        let d = color(8, 8);
        let mut seen: Vec<ImageId> = Vec::new();
        for n in 0..40 {
            let h = w.filled(d);
            assert!(!seen.contains(&h.metal), "{:?} given twice", h.metal);
            seen.push(h.metal);
            if n % 3 == 0 {
                continue;
            }
            w.release(&h);
            let id = h.metal;
            let r = &mut w.r;
            assert_eq!(r.release_image(id), Err(unknown(id, None)));
            let bytes = &h.content.texels;
            let write = r.write_image(id, all(&h), bytes);
            assert_eq!(write, Err(unknown(id, None)));
            let [f, _] = w.frames(SurfaceSize::new(9, 9), &[&h]);
            let r = &mut w.r;
            let mut target = Target::filled(f.size, Color::WHITE);
            let got = r.render(&f, T16, &mut target);
            assert_eq!(got, Err(unknown(id, Some(0))));
            assert_eq!(target, Target::filled(f.size, Color::WHITE));
            let in_place = r.render_in_place(&f, T16, &f.damage).map(|_| ());
            assert_eq!(in_place, Err(unknown(id, Some(0))));
            let plain = Frame::new(SurfaceSize::new(8, 8), BACKGROUND);
            let into = r.render_to_image(&plain, T16, &[], id).map(|_| ());
            assert_eq!(into, Err(unknown(id, None)));
            assert_eq!(r.image_words(id), None);
        }
    }

    fn limits() {
        let mut w = World::new(0x1AA_0099);
        for (width, height) in [(8193, 1), (1, 8193), (0, 4), (4, 0), (8192, 4097)] {
            for kind in [ImageKind::Color, ImageKind::Coverage] {
                let d = desc(width, height, kind);
                let want = d.validate().expect_err("beyond R7");
                let before = w.r.image_log();
                assert_eq!(w.r.create_image(d), Err(want), "{d:?}");
                assert_eq!(w.r.image_log(), before, "{d:?}");
            }
        }
        let size = SurfaceSize::new(48, 40);
        for ((d, opaque), stride) in [
            (color(8192, 4096), 8192),
            (coverage(4096, 8192), 1024),
            (coverage(8191, 5), 2048),
        ] {
            let what = format!("{d:?}");
            let h = w.r.create_image(d).expect("within R7");
            let range = w.r.image_words(h).expect("an image held");
            assert_eq!(range.len(), stride * d.height as usize, "{what}");
            // The last texels, written and drawn; the texels before them
            // are zero.
            let (u, v) = (d.width - 40, d.height.saturating_sub(16));
            let part = TexelRect::new(u.next_multiple_of(4), v, d.width, d.height);
            let bytes = w.random_bytes(d, part);
            w.r.write_image(h, part, &bytes).expect("a write");
            let source = TexelRect::new(part.u0 - 8, v.saturating_sub(4), d.width, d.height);
            // The drawn part as an image of its own.
            let own = desc(source.u1 - source.u0, source.v1 - source.v0, d.kind);
            let mut content = zero_image(own);
            let (du, dv) = (part.u0 - source.u0, part.v0 - source.v0);
            content.write(TexelRect::new(du, dv, own.width, own.height), &bytes);
            for m in [0, 1] {
                let paint = Paint {
                    instance: 0,
                    image: h,
                    source,
                    ax: 1,
                    ay: 2,
                    m,
                    opaque,
                };
                let how = (Color::WHITE, 255);
                let f = painted_frame(size, BACKGROUND, w.cover, how, paint);
                let mut got = Target::new(size);
                w.r.render(&f, T16, &mut got).expect("metal render");
                let own_paint = Paint {
                    source: TexelRect::of_image(own),
                    ..paint
                };
                let want = painted_target(size, BACKGROUND, how, &own_paint, &content);
                let cmp = compare_exact(&got, &want);
                assert!(cmp.equal(), "{what}, m = {m}: {cmp}");
            }
            w.r.release_image(h).expect("an image held");
        }
    }

    // ----------------------------------------------------------- passes

    fn passes() {
        let mut w = World::with_pool(1 << 14, 0x1AA_009A);
        // An odd word before the colour images.
        let c = w.filled(coverage(13, 3));
        let mut a = w.filled(color(31, 17));
        let mut b = w.filled(opaque(31, 17));

        let value = {
            let pass = w.r.image_pass(&[a.metal], &[b.metal]).expect("held");
            assert!(pass.region(c.metal).is_none(), "an image not named");
            let (from, to) = (pass.region(a.metal), pass.region(b.metal));
            let (from, to) = (from.expect("A"), to.expect("B"));
            for region in [&from, &to] {
                assert_eq!(region.size, SurfaceSize::new(31, 17));
                assert_eq!(region.row_bytes, 4 * 31);
                assert_eq!(region.offset % (4 * COLOR_ALIGN as usize), 0);
            }
            let from = (&*from.buffer, from.offset);
            let to = (&*to.buffer, to.offset);
            blit(pass.command_buffer(), from, to, 4 * 31 * 17);
            pass.commit()
        };
        assert!(w.r.completed() <= value);
        let bytes = a.content.texels.to_vec();
        w.cpu.write_image(b.cpu, all(&b), &bytes).expect("a write");
        b.content.write(all(&b), &bytes);
        w.show("copied by a pass", &b);
        assert!(w.r.completed() >= value);
        assert_eq!(pass_read(&mut w, &c), c.content.texels.to_vec());
        {
            let pass = w.r.image_pass(&[c.metal], &[]).expect("held");
            let region = pass.region(c.metal).expect("named");
            assert_eq!(
                (region.row_bytes, region.size),
                (16, SurfaceSize::new(13, 3))
            );
        }

        // A frame before a pass shows the texels before it, one after it
        // those after; the pass runs behind the uploads pending.
        w.r.hold_images(true);
        let (first, first_want) = w.issue(SurfaceSize::new(60, 40), &[&a]);
        w.scribble(&mut a, TexelRect::new(2, 3, 20, 12));
        let before = w.r.image_log();
        assert_eq!(
            pass_read(&mut w, &a),
            a.content.texels.to_vec(),
            "uploads first"
        );
        let log = w.r.image_log();
        assert_eq!(
            log.upload_dispatches,
            before.upload_dispatches + 1,
            "{log:?}"
        );
        w.scribble(&mut a, TexelRect::new(5, 5, 6, 6));
        let bytes = w.random_bytes(a.content.desc, all(&a));
        pass_write(&mut w, &mut a, &bytes);
        w.scribble(&mut a, TexelRect::new(7, 7, 11, 9));
        let (second, second_want) = w.issue(SurfaceSize::new(60, 41), &[&a]);
        assert_pixels("before the pass", &first, &first_want);
        assert_pixels("after the pass", &second, &second_want);
        w.show("after both", &a);

        // Read and written: the first row copied over the last.
        {
            let ids = [a.metal];
            let pass = w.r.image_pass(&ids, &ids).expect("held");
            let region = pass.region(a.metal).expect("named");
            let row = region.row_bytes;
            let from = (&*region.buffer, region.offset);
            let to = (&*region.buffer, region.offset + 16 * row);
            blit(pass.command_buffer(), from, to, row);
            let _value = pass.commit();
        }
        let first_row = a.content.texels[..4 * 31].to_vec();
        let last = TexelRect::new(0, 16, 31, 17);
        w.cpu.write_image(a.cpu, last, &first_row).expect("a write");
        a.content.write(last, &first_row);
        w.show("read and written by one pass", &a);

        // Dropped: nothing committed, uploads and a growth still pending.
        w.scribble(&mut a, TexelRect::new(0, 0, 31, 2));
        let large = w.create(color(200, 200));
        let before = w.r.image_log();
        assert_eq!(
            before.copy_dispatches + 1,
            u64::from(before.grows),
            "{before:?}"
        );
        let (token, _) = w.issue(SurfaceSize::new(20, 20), &[]);
        {
            let pass = w.r.image_pass(&[a.metal], &[b.metal]).expect("held");
            let from = pass.region(a.metal).expect("A");
            let to = pass.region(b.metal).expect("B");
            let from = (&*from.buffer, from.offset);
            let to = (&*to.buffer, to.offset);
            blit(pass.command_buffer(), from, to, 4 * 31 * 17);
        }
        assert_eq!(w.r.image_log(), before, "a pass dropped");
        let value = token.value();
        w.settle(token);
        assert_eq!(w.r.completed(), value, "a pass dropped has no value");
        w.show("the uploads after a pass dropped", &a);
        w.show("an image a dropped pass was to write", &b);
        w.show("a new image after a pass dropped", &large);
        let log = w.r.image_log();
        assert_eq!(log.copy_dispatches, u64::from(log.grows), "{log:?}");
        w.r.hold_images(false);

        // The first image not held, `reads` before `writes`.
        w.release(&c);
        let absent = ImageId(c.metal.0 + 1000);
        for (reads, writes, first) in [
            (vec![a.metal, c.metal], vec![absent], c.metal),
            (vec![a.metal], vec![b.metal, absent, c.metal], absent),
        ] {
            let got = w.r.image_pass(&reads, &writes).map(|_| ());
            assert_eq!(got, Err(unknown(first, None)));
        }
    }

    fn pass_behind_a_frame() {
        let mut running = 0;
        for rep in 0..REPS {
            let what = format!("repetition {rep}");
            let mut w = World::new(0x1AA_00BC + rep as u64);
            let a = w.filled(opaque(20, 20));
            let mut b = w.filled(color(20, 20));
            let c = w.filled(color(20, 20));
            let freed = words(&w, &c);
            let f = w.long(BIG, &[&a]);
            // C copied to B.
            {
                let pass = w.r.image_pass(&[c.metal], &[b.metal]).expect("held");
                let from = pass.region(c.metal).expect("C");
                let to = pass.region(b.metal).expect("B");
                let from = (&*from.buffer, from.offset);
                let to = (&*to.buffer, to.offset);
                blit(pass.command_buffer(), from, to, 4 * 20 * 20);
                let value = pass.commit();
                assert!(value > f.value(), "{what}");
            }
            let bytes = c.content.texels.to_vec();
            w.cpu.write_image(b.cpu, all(&b), &bytes).expect("a write");
            b.content.write(all(&b), &bytes);
            let before = w.r.image_log();
            w.scribble(&mut b, TexelRect::new(2, 2, 9, 17));
            w.release(&c);
            let next = w.filled(color(20, 20));
            if !f.is_complete() {
                running += 1;
                let log = w.r.image_log();
                assert_eq!(log.staged, before.staged + 1, "{what}: {log:?}");
                assert!(!overlap(&words(&w, &next), &freed), "{what}");
            }
            w.show(&format!("{what}, B"), &b);
            w.show(&format!("{what}, the next image"), &next);
        }
        println!("F ran on after the write and the release in {running} of {REPS}");
        assert!(running > 0, "F never outlasted them");
    }

    // --------------------------------------------------- frames in flight

    fn rewrites() {
        let mut running = 0;
        let mut w = World::new(0x1AA_009B);
        let mut a = w.filled(opaque(24, 20));
        let part = w.filled(coverage(30, 30));
        let mut frames: Vec<(InPlace, ImageContent)> = Vec::new();
        for n in 0..8u32 {
            if n % 2 == 0 {
                w.fill(&mut a);
            } else {
                w.render_into(&mut a, &[&part], &[Rect::new(0, 0, 24, 20)]);
            }
            // A target of its own for each.
            let token = w.long(SurfaceSize::new(2048, 2048 - n), &[&a]);
            running += usize::from(frames.last().is_some_and(|(t, _)| !t.is_complete()));
            frames.push((token, a.content.clone()));
        }
        for (n, (token, content)) in frames.iter().enumerate() {
            assert_drawn(&format!("frame {n}"), token, 0, content);
        }
        println!("the frame before was running at {running} of 7");
        assert!(running > 0, "no two frames were in flight");
    }

    fn random() {
        let mut seen = (0, 0, 0);
        for seed in 0..24u64 {
            let mut w = World::with_pool(700, 0x1AA_00A0 + seed);
            let mut held: Vec<Held> = Vec::new();
            let mut tokens: Vec<(InPlace, Target)> = Vec::new();
            for step in 0..120u32 {
                let what = format!("seed {seed}, step {step}");
                let pick = w.rng.below(held.len().max(1));
                match w.rng.below(12) {
                    0 | 1 if held.len() < 7 => {
                        let (x, y) = (1 + w.rng.below(40) as u32, 1 + w.rng.below(30) as u32);
                        let d = [color(x, y), opaque(x, y), coverage(x, y)][w.rng.below(3)];
                        let h = w.create(d);
                        held.push(h);
                    }
                    2 if held.len() > 2 => {
                        let h = held.remove(pick);
                        w.release(&h);
                    }
                    3..=6 if !held.is_empty() => {
                        let rect = random_write_rect(&mut w.rng, held[pick].content.desc);
                        w.scribble(&mut held[pick], rect);
                    }
                    7 if held.len() > 1 => {
                        let mut h = held.remove(pick);
                        if h.content.desc.kind == ImageKind::Color {
                            let (x, y) = (w.rng.range(-5, 20) as i32, w.rng.range(-5, 20) as i32);
                            let sources: Vec<&Held> = held.iter().take(3).collect();
                            w.render_into(&mut h, &sources, &[Rect::new(x, y, x + 17, y + 9)]);
                        }
                        held.push(h);
                    }
                    8 if !held.is_empty() => {
                        let d = held[pick].content.desc;
                        let bytes = w.random_bytes(d, TexelRect::of_image(d));
                        pass_write(&mut w, &mut held[pick], &bytes);
                    }
                    9 => {
                        let on = w.rng.below(2) == 0;
                        w.r.hold_images(on);
                    }
                    _ => {
                        let n = w.rng.below(held.len() + 1);
                        let images: Vec<&Held> = held.iter().rev().take(n).collect();
                        let size = SurfaceSize::new(60, 40 + step);
                        tokens.push(w.issue(size, &images));
                    }
                }
                // Read late, so that what follows a frame runs before the
                // frame is looked at.
                if tokens.len() > 5 {
                    let (token, want) = tokens.remove(0);
                    assert_pixels(&what, &token, &want);
                }
            }
            for (token, want) in &tokens {
                assert_pixels(&format!("seed {seed}"), token, want);
            }
            for (k, h) in held.iter().enumerate() {
                w.show(&format!("seed {seed}, image {k}"), h);
            }
            let log = w.r.image_log();
            println!("seed {seed}: {log:?}");
            seen = (
                seen.0 + log.grows,
                seen.1 + log.staged,
                seen.2 + log.in_place,
            );
        }
        assert!(seen.0 > 24 && seen.1 > 200 && seen.2 > 50, "{seen:?}");
    }

    // ------------------------------------------------------- the frame

    /// What a frame encodes, a line per dispatch.
    fn encoded(f: impl FnOnce()) -> Vec<String> {
        record(true);
        f();
        let lines = take_recording();
        record(false);
        lines.encoded.iter().map(ToString::to_string).collect()
    }

    fn plain_frames() {
        let mut w = World::with_pool(600, 0x1AA_00B0);
        let mut other = World::new(0x1AA_00B0);
        let mut a = w.filled(color(20, 20));
        let size = SurfaceSize::new(80, 50);
        let mut f = Frame::new(size, BACKGROUND);
        f.instances = vec![
            instance(w.x, -100, -120, Color::new(0, 90, 0, 200), 0),
            instance(w.x, 30, 10, Color::new(90, 0, 0, 100), 0),
        ];
        f.damage = vec![Rect::of_surface(size)];
        assert_eq!((w.x, w.cover), (other.x, other.cover), "the same ids");
        let mut check = |w: &mut World, what: &str| {
            let run = |r: &mut MetalRenderer| {
                let mut t = Target::new(size);
                let lines = encoded(|| r.render(&f, T16, &mut t).expect("a plain frame"));
                (lines, t)
            };
            let (with, without) = (run(&mut w.r), run(&mut other.r));
            assert!(!with.0.is_empty());
            assert_eq!(with.0, without.0, "{what}");
            assert_eq!(with.1, without.1, "{what}: pixels");
        };
        check(&mut w, "an image held");
        w.r.hold_images(true);
        w.scribble(&mut a, TexelRect::new(3, 3, 9, 9));
        let before = w.r.image_log();
        check(&mut w, "an upload pending");
        assert_eq!(w.r.image_log(), before, "an upload pending");
        let b = w.create(color(50, 50));
        let before = w.r.image_log();
        assert_eq!((before.grows, before.copy_dispatches), (1, 0), "{before:?}");
        check(&mut w, "a growth copy pending");
        assert_eq!(w.r.image_log(), before, "a growth copy pending");
        w.r.hold_images(false);
        w.show("the image after them", &a);
        w.show("the new image after them", &b);
        check(&mut w, "after frames with paints");
    }

    /// The kernels a frame dispatches, in order.
    fn kernels(lines: &[String]) -> Vec<&str> {
        lines
            .iter()
            .map(|l| l.split(' ').next().expect("a kernel's name"))
            .collect()
    }

    fn dispatches() {
        let size = SurfaceSize::new(128, 96);
        // (images, paints of each, rectangles written to each, growth)
        let run = |images: usize, paints: usize, writes: usize, grow: bool| {
            let mut w = World::with_pool(1 << 14, 0x1AA_00B1);
            let mut held: Vec<Held> = (0..images)
                .map(|k| {
                    let d = [color(16, 12), coverage(16, 12)][k % 2];
                    w.filled(d)
                })
                .collect();
            w.r.hold_images(true);
            for h in &mut held {
                for _ in 0..writes {
                    let rect = random_write_rect(&mut w.rng, h.content.desc);
                    w.scribble(h, rect);
                }
            }
            if grow {
                let _large = w.create(color(200, 200));
            }
            let before = w.r.image_log();
            let mut f = Frame::new(size, BACKGROUND);
            f.damage = vec![Rect::of_surface(size)];
            let n = images.max(1) * paints.max(1);
            for k in 0..n {
                f.instances
                    .push(whole(w.cover, Color::new(9, 9, 9, 90), 200));
                if paints > 0 {
                    f.paints.push(Paint {
                        instance: k as u32,
                        image: held[k % images].metal,
                        source: TexelRect::new(0, 0, 16, 12),
                        ax: (k * 13 % 100) as i32,
                        ay: (k * 5 % 80) as i32,
                        m: (k % 4) as u8,
                        opaque: held[k % images].opaque,
                    });
                }
            }
            let mut t = Target::new(size);
            let lines = encoded(|| w.r.render(&f, T16, &mut t).expect("a frame"));
            let log = w.r.image_log();
            let uploads = log.upload_dispatches - before.upload_dispatches;
            assert_eq!(uploads, u64::from(writes > 0), "{log:?}");
            let copies = log.copy_dispatches - before.copy_dispatches;
            assert_eq!(copies, u64::from(grow), "{log:?}");
            println!(
                "{images} images, {n} paints, {writes} writes each: {:?}",
                kernels(&lines)
            );
            lines.len()
        };
        let plain = run(0, 0, 0, false);
        assert_eq!(run(1, 1, 0, false), plain);
        assert_eq!(run(9, 7, 0, false), plain);
        assert_eq!(run(1, 1, 1, false), plain + 1);
        assert_eq!(run(9, 7, 6, false), plain + 1);
        assert_eq!(run(1, 1, 1, true), plain + 2);
        assert_eq!(run(9, 7, 6, true), plain + 2);
    }

    // ------------------------------------------------------------ waits

    /// A frame that makes `k` images by renders and draws them, in place:
    /// the waits that blocked, and the bytes read back.
    fn frame_of_renders(w: &mut World, into: &[Held], size: SurfaceSize) -> (u32, u64, InPlace) {
        let (mut waits, mut read) = (0, 0);
        for h in into {
            let d = h.content.desc;
            let s = SurfaceSize::new(d.width, d.height);
            let mut f = Frame::new(s, BACKGROUND);
            f.instances = vec![instance(w.x, 5, 5, Color::new(0, 90, 0, 200), 0)];
            let damage = [Rect::of_surface(s)];
            let _token =
                w.r.render_to_image(&f, T16, &damage, h.metal)
                    .expect("a render");
            let log = w.r.frame_log();
            waits += log.waits;
            read += log.bytes_read_back;
        }
        let token = w.long(size, &into.iter().collect::<Vec<_>>());
        let log = w.r.frame_log();
        (waits + log.waits, read + log.bytes_read_back, token)
    }

    /// READING: "0 reads back" is no pixel. A render that takes a frame
    /// slot whose last render was in place reads that render's error word,
    /// 4 bytes (`FrameLog::bytes_read_back`), as it did before images.
    fn no_wait() {
        let mut w = World::new(0x1AA_00B2);
        let into = [w.create(opaque(64, 64))];
        for n in 0..5 {
            let (waits, read, token) = frame_of_renders(&mut w, &into, BIG);
            println!("frame {n}: {waits} waits, {read} bytes read back");
            assert_eq!(waits, 0, "frame {n}");
            assert!(read <= if n == 0 { 0 } else { 8 }, "frame {n}: {read}");
            token.wait();
        }
    }

    /// READING: "`FrameLog::waits` a frame is 1" in a steady stream is
    /// the median frame's. At k = 1 the image's render takes the slot of
    /// the last frame's image, which is free if the GPU has run it, and
    /// the frame takes the slot of the last frame. Issued back to back the
    /// first slot is a race: without validation the CPU wins it, and the
    /// median frame waits twice (5 runs of 5, 2026-12-23).
    fn streams() {
        const FRAMES: u32 = 40;
        for (k, paced) in [(1u32, true), (1, false), (2, true), (2, false)] {
            let mut w = World::new(0x1AA_00B3);
            let into: Vec<Held> = (0..k).map(|_| w.create(opaque(64, 64))).collect();
            let mut waits = Vec::new();
            let mut last = None;
            for _ in 0..FRAMES {
                let (n, _, token) = frame_of_renders(&mut w, &into, BIG);
                waits.push(n);
                assert!(n <= k + 1, "k = {k}: {n} waits in one frame");
                // The images' renders are committed just before the frame.
                while paced && w.r.completed().get() + 1 < token.value().get() {
                    std::thread::sleep(std::time::Duration::from_micros(100));
                }
                last = Some(token);
            }
            last.expect("a frame").wait();
            println!("k = {k}, paced {paced}: waits {waits:?}");
            waits.sort_unstable();
            let median = waits[waits.len() / 2];
            let most = if paced { k } else { k + 1 };
            assert!(
                (1..=most).contains(&median),
                "k = {k}, paced {paced}: {median} waits a frame"
            );
        }
    }

    /// A picture a pass copies into an image: a buffer of its texels, and
    /// what the image then holds.
    type Picture = (Retained<Buffer>, ImageContent);

    /// [`frame_of_renders`] with each image made by a pass of its own,
    /// which copies image i the picture `(n + i) % pictures.len()`.
    fn frame_of_passes(
        w: &mut World,
        into: &mut [Held],
        pictures: &[Picture],
        n: usize,
    ) -> (u32, InPlace) {
        for (i, h) in into.iter_mut().enumerate() {
            let (from, content) = &pictures[(n + i) % pictures.len()];
            let pass = w.r.image_pass(&[], &[h.metal]).expect("an image held");
            let region = pass.region(h.metal).expect("an image of the pass");
            let row = 4 * content.desc.width as usize;
            assert_eq!(region.row_bytes, row, "one copy an image");
            let to = (&*region.buffer, region.offset);
            blit(pass.command_buffer(), (from, 0), to, content.texels.len());
            let _value = pass.commit();
            h.content = content.clone();
        }
        let token = w.long(BIG, &into.iter().collect::<Vec<_>>());
        (w.r.frame_log().waits, token)
    }

    /// One stream of [`streams_of_passes`], a value a frame.
    #[derive(Default)]
    struct Stream {
        /// The waits that blocked, by the frame logs of its renders.
        blocked: Vec<u32>,
        /// The waits made, blocked or not, by all of its calls.
        made: Vec<u64>,
        /// The CPU's time in its calls, the waits included.
        wall: Vec<Duration>,
        /// The frames whose calls ended with the last frame still running.
        overlapped: usize,
    }

    /// The upper median.
    fn median<T: Ord + Copy>(values: &[T]) -> T {
        let mut v = values.to_vec();
        v.sort_unstable();
        v[v.len() / 2]
    }

    /// `frames` frames that each make `k` images, by passes or by renders,
    /// and draw them; `paced` as in [`streams`]. The last frame of a stream
    /// of passes shows what its passes wrote.
    fn stream(k: u32, paced: bool, passes: bool, frames: usize) -> Stream {
        let mut w = World::new(0x1AA_00B4);
        let mut into: Vec<Held> = (0..k).map(|_| w.create(opaque(64, 64))).collect();
        let pictures: Vec<Picture> = (0..3)
            .map(|_| {
                let d = into[0].content.desc;
                let bytes = w.random_bytes(d, TexelRect::of_image(d));
                let buffer = shared_buffer(w.r.device(), &bytes);
                (buffer, ImageContent::new(d, bytes))
            })
            .collect();
        let mut out = Stream::default();
        let mut last: Option<InPlace> = None;
        for n in 0..frames {
            let (start, before) = (Instant::now(), tally());
            let (blocked, token) = if passes {
                frame_of_passes(&mut w, &mut into, &pictures, n)
            } else {
                let (waits, _, token) = frame_of_renders(&mut w, &into, BIG);
                (waits, token)
            };
            out.wall.push(start.elapsed());
            out.made.push(tally().since(before).waits);
            out.blocked.push(blocked);
            out.overlapped += usize::from(last.is_some_and(|l| !l.is_complete()));
            // The images' command buffers are committed just before the
            // frame.
            while paced && w.r.completed().get() + 1 < token.value().get() {
                std::thread::sleep(Duration::from_micros(100));
            }
            last = Some(token);
        }
        let last = last.expect("a frame");
        if passes {
            for (i, h) in into.iter().enumerate() {
                assert_drawn("the last frame", &last, i, &h.content);
            }
        }
        last.wait();
        out
    }

    /// The stream of [`streams`] with its images made by passes, and beside
    /// it the same stream by renders, printed and not judged here.
    ///
    /// READING: prediction 7 gives this side no number, only a report of
    /// `waits_made` and `frame_wall`. Section 2 gives the number: a pass
    /// takes no frame slot, so a frame takes one of the two and waits, if
    /// at all, for the frame two before it. That one is complete once the
    /// GPU has run a pass of the frame between, so a paced frame never
    /// blocks. Either of these would show section 2 wrong:
    ///
    /// - a paced frame that blocks, or a frame issued back to back that
    ///   blocks twice, at either k;
    /// - a frame that makes two waits, blocked or not. `waits_made` is
    ///   counted over all of a frame's calls, so a wait in `image_pass` or
    ///   `commit` is in it. It is 1 a frame but for the first use of each
    ///   of the two slots, and does not depend on k; by renders it is
    ///   k + 1.
    ///
    /// Back to back a frame blocks once where the GPU needs longer for a
    /// frame than the CPU, which this case prints and does not require.
    /// The paced frames mean something only if the last frame still ran
    /// when a frame had been issued: that is counted, and required once.
    /// The times are those of a validated run, not a measurement.
    fn streams_of_passes() {
        const FRAMES: usize = 40;
        for (k, paced) in [(1u32, true), (1, false), (2, true), (2, false)] {
            for passes in [false, true] {
                let s = stream(k, paced, passes, FRAMES);
                let what = format!(
                    "k = {k}, paced {paced}, by {}",
                    if passes { "passes" } else { "renders" }
                );
                println!(
                    "{what}: median waits {} blocked, {} made; median wall {:?}; {} of {FRAMES} \
                     issued while the last frame ran; blocked {:?}",
                    median(&s.blocked),
                    median(&s.made),
                    median(&s.wall),
                    s.overlapped,
                    s.blocked
                );
                if !passes {
                    continue;
                }
                let most = u32::from(!paced);
                assert!(
                    s.blocked.iter().all(|&n| n <= most),
                    "{what}: more than {most} waits blocked in a frame: {:?}",
                    s.blocked
                );
                let made: u64 = s.made.iter().sum();
                assert!(
                    s.made.iter().all(|&n| n <= 1) && made >= (FRAMES - SLOTS) as u64,
                    "{what}: waits made {:?}",
                    s.made
                );
                assert!(
                    s.overlapped > 0,
                    "{what}: no frame outlasted the next's issue"
                );
            }
        }
    }
}
