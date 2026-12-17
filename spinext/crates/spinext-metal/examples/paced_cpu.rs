// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the CPU time of a paced full redraw is (reported in
//! `spinext/reports/s4-metal-performance.md`, "The paced full redraw's
//! CPU time"): a diagnostic program, separate from the renderer's normal
//! path.
//!
//! ```text
//! cargo run --release -p spinext-metal --example paced_cpu -- OUT_DIR [--runs N] [--only SCENE]
//! ```
//!
//! Writes `OUT_DIR/paced-cpu.tsv`. Scenes Glyph, Line and Paragraph,
//! 1280 × 800, `metal` at T16. Every block runs at one cadence with the
//! reference-timing program's rules: back to back after a warm-up (at
//! least 30 frames and 0.5 s, until the median of the last 8 frames'
//! wall is within 3% of the 8 before, at most 2 s), or paced, one frame
//! started every 16.7 ms after 30 paced frames, the pace carried on into
//! the timed frames. Then `--runs` frames (31 by default) are timed;
//! rows give the median (a true median at the default odd count; with
//! an even count, the upper of the two middle values), minimum and
//! maximum. The measuring thread runs
//! at `QOS_CLASS_USER_INTERACTIVE`.
//!
//! Every part of a frame is measured by its wall time, the thread's CPU
//! time (`CLOCK_THREAD_CPUTIME_ID`), and the process's minor page faults
//! and voluntary and involuntary context switches (`getrusage`). Before
//! and after the frame a fixed arithmetic loop (a dependent chain of
//! `LOOP` multiply-adds) is timed by the thread's CPU time, and the CPU
//! the thread is on is read (`TPIDR_EL0`'s low bits; on the M1 Max CPUs 0
//! and 1 are the efficiency cluster).
//!
//! `metal` variants of the full redraw (every raster released before the
//! frame, not timed, and a new `Target`, as the reference-timing program
//! does):
//!
//! The releases are timed too (`release`, before the pace's sleep), but
//! are outside the reference-timing program's timed region.
//!
//! - `normal`: `queue` (`rasterize_all`), `frame` (`to_frame`), `render`
//!   (`render()`: the flush encoded into the render's command buffer,
//!   the tables, writes, encode, commit, the wait and the copy back).
//!   The reference-timing program's `cpu` is their sum.
//! - `split`: `queue`, `frame`, `flush` (the flush in a command buffer of
//!   its own, committed, not waited for: chains, staging writes,
//!   encode, commit), `issue` (`render_in_place`: tables, writes,
//!   encode, commit), `wait` (`InPlace::wait`, blocking), `copy`
//!   (`InPlace::pixels`, the whole target copied into a new `Vec`).
//! - `poll`: as `split`, the wait by polling `InPlace::is_complete`
//!   until the GPU is done (`wait`), then `InPlace::wait`.
//! - `parts`: `queue_fill`'s CPU work done once more before the frame by
//!   `MetalRenderer::time_queue_parts` (segments, bounds, items, wall
//!   time), then `normal`'s parts.
//! - `prepare`: `spinext_core::prepare` of every fill (`prepare`), then
//!   `normal`'s parts on the fills it prepared.
//! - `spin`: `normal` after a 1 ms busy loop before the frame (not
//!   timed; the pace is kept).
//! - `pretouch`: `normal` after, just before the frame (not timed),
//!   every prepared segment is read and one byte per 64 of the new
//!   target written. The renderer's own lists and staging buffers are
//!   kept between frames and cannot be reached from here.
//!
//! `vello_hybrid` (the reference program's translation of the scene):
//! `normal`: `record` (the scene recorded: flattening and strips),
//! `encode` (`Renderer::render` into an encoder, `finish`), `submit`,
//! `wait`; and `spin`, the same after a 1 ms busy loop.

#[cfg(target_os = "macos")]
fn main() {
    imp::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("paced_cpu: needs macOS and a Metal device");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod imp {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::hint::black_box;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{Duration, Instant};
    use std::{env, fs, thread};

    use spinext_core::layout::{BatchItem, Segment};
    use spinext_core::{
        Color, Fill, FillRule, Path, PathCommand, Point, PreparedFill, RasterId, Rect, Renderer,
        SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_testkit::multiapp::{Config, Granularity, MultiApp};
    use spinext_testkit::scene::{FillId, SceneDesc, clip_fill, fill_bounds};
    use vello_common::kurbo::{self, Affine, BezPath};
    use vello_common::peniko;

    const TILE: TileSize = TileSize::T16;
    const WARM_MIN: usize = 30;
    const WARM_MIN_TIME: Duration = Duration::from_millis(500);
    const WARM_MAX: Duration = Duration::from_secs(2);
    const WARM_WINDOW: usize = 8;
    const WARM_TOLERANCE: f64 = 0.03;
    const PACED_WARMUP: usize = 30;
    const PERIOD: Duration = Duration::from_micros(16_667);
    const SPIN: Duration = Duration::from_millis(1);
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
    /// Iterations of the fixed loop.
    const LOOP: u64 = 20_000;

    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        fn getrusage(who: i32, usage: *mut [i64; 18]) -> i32;
        fn clock_gettime(clock: u32, tp: *mut [i64; 2]) -> i32;
    }

    /// The process's (minor page faults, voluntary context switches,
    /// involuntary context switches) so far.
    fn usage() -> [f64; 3] {
        let mut u = [0i64; 18];
        // SAFETY: `u` is as large as macOS's `struct rusage` and writable.
        let rc = unsafe { getrusage(0, &mut u) };
        assert_eq!(rc, 0, "getrusage");
        [u[8] as f64, u[16] as f64, u[17] as f64]
    }

    /// The calling thread's CPU time in microseconds.
    fn thread_cpu_us() -> f64 {
        let mut t = [0i64; 2];
        // SAFETY: a writable timespec; 16 is CLOCK_THREAD_CPUTIME_ID.
        let rc = unsafe { clock_gettime(16, &mut t) };
        assert_eq!(rc, 0, "clock_gettime");
        t[0] as f64 * 1e6 + t[1] as f64 / 1e3
    }

    /// The CPU the thread runs on: `TPIDR_EL0`'s low 12 bits, where macOS
    /// keeps the CPU number for user space.
    fn cpu_number() -> f64 {
        let v: u64;
        // SAFETY: reads a register user space may read.
        unsafe { core::arch::asm!("mrs {}, tpidr_el0", out(reg) v) };
        (v & 0xfff) as f64
    }

    type Measures = Vec<(String, f64)>;

    /// The fixed loop: its thread CPU time in microseconds, and the CPU
    /// before it.
    fn probe(name: &str, m: &mut Measures) {
        let cpu = cpu_number();
        let c0 = thread_cpu_us();
        let mut x = black_box(1u64);
        for i in 0..LOOP {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(i);
        }
        black_box(x);
        m.push((format!("{name}_loop_cpu"), thread_cpu_us() - c0));
        m.push((format!("{name}_cpu_number"), cpu));
    }

    /// Runs `f` and records its wall and thread CPU time, page faults and
    /// context switches under `name`.
    fn span<R>(name: &str, m: &mut Measures, f: impl FnOnce() -> R) -> R {
        let (u0, c0, t0) = (usage(), thread_cpu_us(), Instant::now());
        let r = f();
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let (c1, u1) = (thread_cpu_us(), usage());
        m.push((format!("{name}_wall"), wall));
        m.push((format!("{name}_cpu"), c1 - c0));
        m.push((format!("{name}_minflt"), u1[0] - u0[0]));
        m.push((format!("{name}_vcsw"), u1[1] - u0[1]));
        m.push((format!("{name}_ivcsw"), u1[2] - u0[2]));
        r
    }

    fn spin() {
        let t = Instant::now();
        while t.elapsed() < SPIN {
            std::hint::spin_loop();
        }
    }

    /// The median of `v`; with an even count, the upper of the two
    /// middle values (the upper median).
    fn median(v: &[f64]) -> f64 {
        let mut v = v.to_vec();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Cadence {
        B2b,
        Paced,
    }

    /// Runs `setup` then `body` per frame at `cadence`, warmed up as the
    /// module says, then `runs` timed frames; per measure, median, min,
    /// max, and the frames' values in order.
    fn run(
        cadence: Cadence,
        runs: usize,
        mut setup: impl FnMut(),
        mut body: impl FnMut() -> Measures,
    ) -> Vec<(String, [f64; 3], Vec<f64>)> {
        let mut deadline = Instant::now();
        let mut frame = || {
            setup();
            if cadence == Cadence::Paced {
                let now = Instant::now();
                if deadline > now {
                    thread::sleep(deadline - now);
                }
            }
            deadline = Instant::now() + PERIOD;
            let t = Instant::now();
            let m = objc2::rc::autoreleasepool(|_| body());
            (m, t.elapsed().as_secs_f64())
        };
        if cadence == Cadence::Paced {
            for _ in 0..PACED_WARMUP {
                frame();
            }
        } else {
            let start = Instant::now();
            let mut times = Vec::new();
            loop {
                times.push(frame().1);
                let n = times.len();
                if n >= WARM_MIN.max(2 * WARM_WINDOW) && start.elapsed() >= WARM_MIN_TIME {
                    let last = median(&times[n - WARM_WINDOW..]);
                    let before = median(&times[n - 2 * WARM_WINDOW..n - WARM_WINDOW]);
                    if (last - before).abs() <= WARM_TOLERANCE * before {
                        break;
                    }
                }
                if start.elapsed() >= WARM_MAX {
                    break;
                }
            }
        }
        let mut samples: Vec<(String, Vec<f64>)> = Vec::new();
        for _ in 0..runs {
            for (name, v) in frame().0 {
                match samples.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, l)) => l.push(v),
                    None => samples.push((name, vec![v])),
                }
            }
        }
        samples
            .into_iter()
            .map(|(name, v)| {
                let mut s = v.clone();
                s.sort_by(f64::total_cmp);
                (name, [s[s.len() / 2], s[0], s[s.len() - 1]], v)
            })
            .collect()
    }

    fn multiapp(name: &str) -> SceneDesc {
        let granularity = match name {
            "glyph" => Granularity::Glyph,
            "line" => Granularity::Line,
            "paragraph" => Granularity::Paragraph,
            other => panic!("no scene {other}"),
        };
        MultiApp::new(Config {
            granularity,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font file")
        .scene()
        .0
    }

    fn whole(desc: &SceneDesc) -> SceneDesc {
        let mut d = desc.clone();
        d.frame.damage = vec![Rect::of_surface(desc.frame.size)];
        d
    }

    fn prepared(desc: &SceneDesc) -> (Vec<FillId>, Vec<PreparedFill>) {
        desc.fills
            .iter()
            .map(|(&id, fill)| (id, spinext_core::prepare(fill).expect("prepares")))
            .unzip()
    }

    fn cpu_bytes(desc: &SceneDesc) -> Vec<u8> {
        let (ids, list) = prepared(desc);
        let mut cpu = CpuRenderer::new();
        let rasters: BTreeMap<FillId, RasterId> = ids
            .into_iter()
            .zip(cpu.rasterize_all(&list).expect("rasterizes"))
            .collect();
        let frame = desc.to_frame(&rasters).expect("a frame");
        let mut target = Target::new(frame.size);
        cpu.render(&frame, TILE, &mut target).expect("renders");
        target.into_bytes()
    }

    /// Reads every segment of `list` and writes one byte per 64 of
    /// `target`: the frame's input and its copy back's destination brought
    /// into the caches.
    fn pretouch(list: &[PreparedFill], target: &mut Target) {
        let mut sum = 0i64;
        for f in list {
            for s in &f.segments {
                sum = sum.wrapping_add(i64::from(s.x0 ^ s.y1));
            }
        }
        black_box(sum);
        let bytes = target.as_bytes_mut();
        let mut i = 0;
        while i < bytes.len() {
            // SAFETY: `i` is within the slice.
            unsafe { bytes.as_mut_ptr().add(i).write_volatile(0) };
            i += 64;
        }
    }

    struct Metal {
        r: MetalRenderer,
        ids: Vec<FillId>,
        list: Vec<PreparedFill>,
        rasters: BTreeMap<FillId, RasterId>,
        target: Target,
        segments: Vec<Segment>,
        items: Vec<BatchItem>,
    }

    impl Metal {
        fn release_all(&mut self) {
            for (_, id) in std::mem::take(&mut self.rasters) {
                self.r.release(id).expect("releases");
            }
            self.r.take_render_times();
        }

        fn queue(&mut self, m: &mut Measures, list: Option<&[PreparedFill]>) {
            let list = list.unwrap_or(&self.list);
            let r = &mut self.r;
            let ids = span("queue", m, || r.rasterize_all(list).expect("rasterizes"));
            self.rasters = self.ids.iter().copied().zip(ids).collect();
        }

        fn gpu(&mut self, m: &mut Measures) {
            let t = self.r.take_render_times();
            m.push((
                "gpu_cb_us".into(),
                t.iter().map(|p| p.gpu_seconds).sum::<f64>() * 1e6,
            ));
        }

        /// `normal`'s parts after the queue.
        fn normal_rest(&mut self, whole: &SceneDesc, m: &mut Measures) {
            let rasters = &self.rasters;
            let frame = span("frame", m, || whole.to_frame(rasters).expect("a frame"));
            let (r, target) = (&mut self.r, &mut self.target);
            span("render", m, || {
                r.render(&frame, TILE, target).expect("renders")
            });
            self.gpu(m);
        }

        fn split(&mut self, whole: &SceneDesc, m: &mut Measures, poll: bool) {
            self.queue(m, None);
            let rasters = &self.rasters;
            let frame = span("frame", m, || whole.to_frame(rasters).expect("a frame"));
            let r = &mut self.r;
            span("flush", m, || r.flush_no_wait());
            let token = span("issue", m, || {
                r.render_in_place(&frame, TILE, &frame.damage)
                    .expect("renders")
            });
            span("wait", m, || {
                if poll {
                    while !token.is_complete() {
                        std::hint::spin_loop();
                    }
                }
                token.wait();
            });
            let px = span("copy", m, || token.pixels());
            black_box(&px);
            self.gpu(m);
        }
    }

    type Rows = Vec<String>;

    fn emit(rows: &mut Rows, notes: &mut Rows, head: &str, out: Vec<(String, [f64; 3], Vec<f64>)>) {
        for (name, [med, min, max], v) in out {
            let line = format!("{head}\t{name}\t{med:.3}\t{min:.3}\t{max:.3}");
            eprintln!("{line}");
            rows.push(line);
            if name.ends_with("cpu_number")
                || name.ends_with("_cpu")
                || name.ends_with("_wall")
                || name == "gpu_cb_us"
            {
                let all: Vec<String> = v.iter().map(|x| format!("{x:.0}")).collect();
                notes.push(format!(
                    "{head} {name}, every run in order: {}",
                    all.join(",")
                ));
            }
        }
    }

    fn metal_scene(scene: &str, runs: usize, rows: &mut Rows, notes: &mut Rows) {
        let desc = multiapp(scene);
        let size = desc.frame.size;
        let wd = whole(&desc);
        let (ids, list) = prepared(&desc);
        let mut mm = Metal {
            r: MetalRenderer::new().expect("a Metal device"),
            ids,
            list,
            rasters: BTreeMap::new(),
            target: Target::new(size),
            segments: Vec::new(),
            items: Vec::new(),
        };
        mm.r.set_probe(false).expect("a probe");
        // The check: a full redraw equals cpu's.
        let mut m = Measures::new();
        mm.queue(&mut m, None);
        mm.normal_rest(&wd, &mut m);
        assert!(
            mm.target.as_bytes() == cpu_bytes(&wd).as_slice(),
            "CHECK FAILED: {scene}: metal differs from cpu"
        );
        let fills: Vec<std::sync::Arc<Fill>> = desc.fills.values().cloned().collect();
        let mm = std::cell::RefCell::new(mm);
        for variant in [
            "normal", "split", "poll", "parts", "prepare", "spin", "pretouch",
        ] {
            for cadence in [Cadence::B2b, Cadence::Paced] {
                let released = std::cell::RefCell::new(Measures::new());
                let setup = || {
                    let mut s = mm.borrow_mut();
                    let mut r = released.borrow_mut();
                    r.clear();
                    span("release", &mut r, || s.release_all());
                    s.target = Target::new(size);
                };
                let body = || {
                    let mut m = released.borrow().clone();
                    let mut s = mm.borrow_mut();
                    let s = &mut *s;
                    if variant == "spin" {
                        spin();
                    }
                    if variant == "pretouch" {
                        pretouch(&s.list, &mut s.target);
                    }
                    probe("start", &mut m);
                    match variant {
                        "split" => s.split(&wd, &mut m, false),
                        "poll" => s.split(&wd, &mut m, true),
                        "prepare" => {
                            let list = span("prepare", &mut m, || {
                                fills
                                    .iter()
                                    .map(|f| spinext_core::prepare(f).expect("prepares"))
                                    .collect::<Vec<_>>()
                            });
                            s.queue(&mut m, Some(&list));
                            s.normal_rest(&wd, &mut m);
                        }
                        _ => {
                            if variant == "parts" {
                                let p = MetalRenderer::time_queue_parts(
                                    &s.list,
                                    &mut s.segments,
                                    &mut s.items,
                                );
                                for (n, v) in ["q_segments", "q_bounds", "q_items"].iter().zip(p) {
                                    m.push((format!("{n}_wall"), v));
                                }
                            }
                            s.queue(&mut m, None);
                            s.normal_rest(&wd, &mut m);
                        }
                    }
                    probe("end", &mut m);
                    m
                };
                let out = run(cadence, runs, setup, body);
                let c = if cadence == Cadence::Paced {
                    "16.7ms"
                } else {
                    "b2b"
                };
                emit(rows, notes, &format!("{scene}\tmetal\t{variant}\t{c}"), out);
            }
        }
    }

    // --------------------------------------------- vello_hybrid (as reference-timing)

    type VelloColor = vello_common::color::AlphaColor<vello_common::color::Srgb>;

    fn straight(c: Color, opacity: u8) -> Option<[f32; 4]> {
        if c.a == 0 || opacity == 0 {
            return None;
        }
        let a = f32::from(c.a);
        Some([
            f32::from(c.r) / a,
            f32::from(c.g) / a,
            f32::from(c.b) / a,
            a / 255.0 * f32::from(opacity) / 255.0,
        ])
    }

    fn cutting_clip(desc: &SceneDesc, k: usize) -> Option<Rect> {
        let inst = &desc.frame.instances[k];
        let b = fill_bounds(&desc.fills[&inst.fill])?;
        let c = inst.clip;
        let inside = c.x0 <= b.x0 + inst.dx
            && c.y0 <= b.y0 + inst.dy
            && b.x1 + inst.dx <= c.x1
            && b.y1 + inst.dy <= c.y1;
        (!inside).then_some(c)
    }

    fn bez_path(path: &Path) -> BezPath {
        let mut out = BezPath::new();
        let p = |q: &Point| kurbo::Point::new(q.x, q.y);
        for cmd in &path.commands {
            match cmd {
                PathCommand::MoveTo(a) => out.move_to(p(a)),
                PathCommand::LineTo(a) => out.line_to(p(a)),
                PathCommand::QuadTo(c, a) => out.quad_to(p(c), p(a)),
                PathCommand::CubicTo(c1, c2, a) => out.curve_to(p(c1), p(c2), p(a)),
                PathCommand::Close => out.close_path(),
            }
        }
        out
    }

    fn affine(fill: &Fill, dx: i32, dy: i32) -> Affine {
        let m = fill.transform;
        Affine::new([m.m00, m.m10, m.m01, m.m11, f64::from(dx), f64::from(dy)])
    }

    fn rule(r: FillRule) -> peniko::Fill {
        match r {
            FillRule::NonZero => peniko::Fill::NonZero,
            FillRule::EvenOdd => peniko::Fill::EvenOdd,
        }
    }

    fn kurbo_rect(r: Rect) -> kurbo::Rect {
        kurbo::Rect::new(
            f64::from(r.x0),
            f64::from(r.y0),
            f64::from(r.x1),
            f64::from(r.y1),
        )
    }

    enum Op {
        Push {
            clip: Option<(usize, Affine, peniko::Fill)>,
            opacity: f32,
        },
        Pop,
        Draw {
            path: usize,
            transform: Affine,
            rule: peniko::Fill,
            color: VelloColor,
            clip: Option<kurbo::Rect>,
        },
    }

    struct VScene {
        paths: Vec<BezPath>,
        background: Option<VelloColor>,
        ops: Vec<Op>,
    }

    /// The reference-timing program's translation of a frame.
    fn vscene(desc: &SceneDesc) -> VScene {
        let index: BTreeMap<FillId, usize> = desc
            .fills
            .keys()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();
        let paths = desc.fills.values().map(|f| bez_path(&f.path)).collect();
        let mut ops = Vec::new();
        let mut open: Vec<(u32, bool)> = Vec::new();
        for (k, inst) in desc.frame.instances.iter().enumerate() {
            let chain = desc.frame.chain(inst.group);
            while let Some(&(g, pushed)) = open.last() {
                let depth = open.len();
                if depth <= chain.len() && chain[depth - 1] == g {
                    break;
                }
                open.pop();
                if pushed {
                    ops.push(Op::Pop);
                }
            }
            while open.len() < chain.len() {
                let g = chain[open.len()];
                let group = desc.frame.group(g).expect("group");
                let pushed = group.opacity != 255 || group.clip.is_some();
                if pushed {
                    let clip = clip_fill(group).map(|id| {
                        let c = group.clip.expect("clip");
                        let fill = &desc.fills[&id];
                        (index[&id], affine(fill, c.dx, c.dy), rule(fill.rule))
                    });
                    ops.push(Op::Push {
                        clip,
                        opacity: f32::from(group.opacity) / 255.0,
                    });
                }
                open.push((g, pushed));
            }
            let Some([r, g, b, a]) = straight(inst.color, inst.opacity) else {
                continue;
            };
            let fill = &desc.fills[&inst.fill];
            ops.push(Op::Draw {
                path: index[&inst.fill],
                transform: affine(fill, inst.dx, inst.dy),
                rule: rule(fill.rule),
                color: VelloColor::new([r, g, b, a]),
                clip: cutting_clip(desc, k).map(kurbo_rect),
            });
        }
        for (_, pushed) in open.into_iter().rev() {
            if pushed {
                ops.push(Op::Pop);
            }
        }
        let background = straight(desc.frame.background, 255).map(VelloColor::new);
        VScene {
            paths,
            background,
            ops,
        }
    }

    struct Hybrid {
        device: wgpu::Device,
        queue: wgpu::Queue,
        view: wgpu::TextureView,
        renderer: vello_hybrid::Renderer,
        resources: vello_hybrid::Resources,
        scene: vello_hybrid::Scene,
        vs: VScene,
        size: SurfaceSize,
    }

    impl Hybrid {
        fn new(desc: &SceneDesc) -> Self {
            let size = desc.frame.size;
            let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
            d.backends = wgpu::Backends::METAL;
            d.flags = wgpu::InstanceFlags::empty();
            let instance = wgpu::Instance::new(d);
            let adapter = pollster::block_on(
                instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
            )
            .expect("a wgpu adapter");
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                    .expect("a wgpu device");
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let (renderer, resources) = vello_hybrid::Renderer::new(
                &device,
                &vello_hybrid::RenderTargetConfig {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    width: size.width,
                    height: size.height,
                },
            );
            Hybrid {
                device,
                queue,
                view,
                renderer,
                resources,
                scene: vello_hybrid::Scene::new(
                    u16::try_from(size.width).expect("width"),
                    u16::try_from(size.height).expect("height"),
                ),
                vs: vscene(desc),
                size,
            }
        }

        fn record(&mut self) {
            let ctx = &mut self.scene;
            let s = &self.vs;
            ctx.reset();
            if let Some(bg) = s.background {
                ctx.set_transform(Affine::IDENTITY);
                ctx.set_fill_rule(peniko::Fill::NonZero);
                ctx.set_paint(bg);
                ctx.fill_rect(&kurbo_rect(Rect::of_surface(self.size)));
            }
            for op in &s.ops {
                match op {
                    Op::Push { clip, opacity } => match clip {
                        Some((path, transform, r)) => {
                            ctx.set_transform(*transform);
                            ctx.set_fill_rule(*r);
                            ctx.push_layer(Some(&s.paths[*path]), None, Some(*opacity), None, None);
                        }
                        None => ctx.push_opacity_layer(*opacity),
                    },
                    Op::Pop => ctx.pop_layer(),
                    Op::Draw {
                        path,
                        transform,
                        rule,
                        color,
                        clip,
                    } => {
                        if let Some(rect) = clip {
                            ctx.set_transform(Affine::IDENTITY);
                            ctx.push_clip_rect(rect);
                        }
                        ctx.set_transform(*transform);
                        ctx.set_fill_rule(*rule);
                        ctx.set_paint(*color);
                        ctx.fill_path(&s.paths[*path]);
                        if clip.is_some() {
                            ctx.pop_clip_path();
                        }
                    }
                }
            }
        }

        fn frame(&mut self, m: &mut Measures) {
            span("record", m, || self.record());
            let cb = span("encode", m, || {
                let mut encoder = self
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                self.renderer
                    .render(
                        &self.scene,
                        &mut self.resources,
                        &self.device,
                        &self.queue,
                        &mut encoder,
                        &vello_hybrid::RenderSize {
                            width: self.size.width,
                            height: self.size.height,
                        },
                        &self.view,
                        &vello_hybrid::TextureBindings::new(),
                        vello_hybrid::ClearSettings::default(),
                        vello_hybrid::RenderRegion::Full,
                    )
                    .expect("vello_hybrid renders");
                encoder.finish()
            });
            span("submit", m, || self.queue.submit([cb]));
            span("wait", m, || {
                self.device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .expect("the GPU completes")
            });
        }
    }

    fn hybrid_scene(scene: &str, runs: usize, rows: &mut Rows, notes: &mut Rows) {
        let desc = multiapp(scene);
        let h = std::cell::RefCell::new(Hybrid::new(&desc));
        for variant in ["normal", "spin"] {
            for cadence in [Cadence::B2b, Cadence::Paced] {
                let body = || {
                    let mut m = Measures::new();
                    if variant == "spin" {
                        spin();
                    }
                    probe("start", &mut m);
                    h.borrow_mut().frame(&mut m);
                    probe("end", &mut m);
                    m
                };
                let out = run(cadence, runs, || {}, body);
                let c = if cadence == Cadence::Paced {
                    "16.7ms"
                } else {
                    "b2b"
                };
                emit(
                    rows,
                    notes,
                    &format!("{scene}\tvello_hybrid\t{variant}\t{c}"),
                    out,
                );
            }
        }
    }

    fn command(args: &[&str]) -> String {
        Command::new(args[0])
            .args(&args[1..])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_else(|| "unknown".to_owned())
    }

    pub fn main() {
        let raw: Vec<String> = env::args().skip(1).collect();
        let usage = "usage: paced_cpu OUT_DIR [--runs N] [--only SCENE]";
        let (mut dir, mut runs, mut only) = (None, 31, None::<String>);
        let mut it = raw.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--runs" => runs = it.next().expect(usage).parse().expect(usage),
                "--only" => only = Some(it.next().expect(usage).clone()),
                _ if dir.is_none() && !a.starts_with('-') => dir = Some(PathBuf::from(a)),
                _ => panic!("{usage}"),
            }
        }
        let dir = dir.expect(usage);
        // SAFETY: a valid class and relative priority 0.
        let rc = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
        assert_eq!(rc, 0, "pthread_set_qos_class_self_np");
        let load_start = command(&["sysctl", "-n", "vm.loadavg"]);
        let (mut rows, mut notes) = (Rows::new(), Rows::new());
        for scene in ["glyph", "line", "paragraph"] {
            if only.as_deref().is_some_and(|o| o != scene) {
                continue;
            }
            metal_scene(scene, runs, &mut rows, &mut notes);
            hybrid_scene(scene, runs, &mut rows, &mut notes);
        }
        let dirty = !command(&["git", "status", "--porcelain", "--untracked-files=no"]).is_empty();
        let mut s = String::new();
        let header = [
            "paced full redraw CPU time by part (spinext/crates/spinext-metal/examples/paced_cpu.rs), \
             for spinext/reports/s4-metal-performance.md, \"The paced full redraw's CPU time\""
                .to_owned(),
            format!(
                "commit: {}{}",
                command(&["git", "rev-parse", "HEAD"]),
                if dirty { " with uncommitted changes to tracked files" } else { "" }
            ),
            format!("date: {}", command(&["date", "-u", "+%Y-%m-%dT%H:%M:%SZ"])),
            format!(
                "machine: {}, macOS {}",
                command(&["sysctl", "-n", "machdep.cpu.brand_string"]),
                command(&["sw_vers", "-productVersion"])
            ),
            format!("command: paced_cpu {}", raw.join(" ")),
            format!(
                "runs: {runs} per block; b2b after a warm-up (at least {WARM_MIN} frames and 0.5 s, settled within 3% over {WARM_WINDOW} frames, at most 2 s); 16.7ms after {PACED_WARMUP} paced frames; 1280 x 800, T16; QOS_CLASS_USER_INTERACTIVE; fixed loop {LOOP} dependent multiply-adds; µs unless the measure says otherwise"
            ),
            format!("load average at start: {load_start}"),
            format!("load average at end: {}", command(&["sysctl", "-n", "vm.loadavg"])),
        ];
        for h in header.iter().chain(&notes) {
            writeln!(s, "# {h}").unwrap();
        }
        writeln!(
            s,
            "scene\trenderer\tvariant\tcadence\tmeasure\tmedian\tmin\tmax"
        )
        .unwrap();
        for r in &rows {
            writeln!(s, "{r}").unwrap();
        }
        fs::create_dir_all(&dir).expect("the output directory");
        fs::write(dir.join("paced-cpu.tsv"), s).expect("written");
        eprintln!("written to {}", dir.join("paced-cpu.tsv").display());
    }
}
