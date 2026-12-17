// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Timing of `metal` against its references on the multi-app scenes:
//! design/007, "Measuring: cadence and the reference".
//!
//! ```text
//! cargo run --release -p spinext-metal --example reference-timing -- OUT_DIR \
//!     [--runs N] [--only NAME[,NAME...]] [--pause SECONDS] [--gap SECONDS] \
//!     [--qos interactive|default] [--samples]
//! ```
//!
//! A configuration is `SCENE/RENDERER`: SCENE one of the multi-app
//! scenes (`glyph`, `line`, `paragraph`, each also `-rounded`; synthetic
//! glyphs; 1280 × 800), RENDERER `metal`, `vello_hybrid` (the workspace's
//! pin) or `vello` (the compute Vello of the same revision). Each runs in
//! a child process (this program again, `reference-timing child RUNS
//! CONFIG`) that is killed after [`CHILD_TIMEOUT`], with every `MTL_*`
//! variable removed from its environment; wgpu's instance is made with no
//! debugging or validation flags. The run pauses `--pause` seconds (90 by
//! default) before the first child and `--gap` seconds (2 by default)
//! before each, and records the load average at its start, before each
//! child and at its end. `--only` keeps the configurations whose names
//! contain one of the given strings. A child that fails, a check
//! included, or times out stops the run, and nothing is written.
//!
//! The measuring thread (each child's main thread, which calls the
//! renderers) runs at the quality-of-service class `--qos` gives:
//! `interactive` (the default) sets `QOS_CLASS_USER_INTERACTIVE`, the
//! class of a compositor's render thread, with
//! `pthread_set_qos_class_self_np`; `default` leaves the class the
//! process starts with. The header records the setting and the class
//! the thread reports. `--samples` also writes every timed run's value
//! to `samples.tsv` beside the data file.
//!
//! Frames (the `frame` column):
//!
//! - `full`: a full redraw from fills already prepared (paths retained,
//!   rasters not). `metal`: every raster of the previous run is released
//!   (not timed), then every fill, prepared once before the timing, is
//!   rasterized with one `rasterize_all`, the frame is built and rendered
//!   over the whole surface with `render()` (the copy back included). The
//!   references: the scene recorded (its paths flattened) and rendered.
//!   A reference retains nothing, so its retained frame is this one, and
//!   its `full` frame is also its frame in which every fill is new.
//! - `full-new`: a full redraw in which every fill is new (design/007's
//!   "Full redraw"), `metal` and `metal_in_place` only: every raster of
//!   the previous run is released (not timed), then in the timed region
//!   every fill is prepared (`spinext_core::prepare`, flattening its
//!   curves into segments), rasterized with one `rasterize_all`, the
//!   frame built with `to_frame` and rendered over the whole surface to
//!   GPU completion: `metal` by `render()` with the copy back into the
//!   caller's `Target`, `metal_in_place` by `render_in_place` and its
//!   wait, with no copy. The references' like-for-like frame is their
//!   `full`, whose timed region holds the recording (flattening every
//!   path) and the render to GPU completion, with no read-back.
//! - `retained-whole`: `metal` only, a render with whole-surface damage
//!   of rasters that exist.
//! - `window`: the 640 × 400 damage of `spinext-simd`'s timing. `metal`:
//!   a retained render with that damage. `vello_hybrid`: the whole scene
//!   recorded and rendered into that region of a texture holding a full
//!   frame.
//! - `window-culled`: `vello_hybrid` with the caller culling: only the
//!   instances whose bounds meet the region are recorded, under a clip
//!   rectangle of it.
//!
//! Cadences: `b2b`, frames back to back; `16.7ms`, each frame started at
//! a deadline 16.7 ms after the previous frame's start (sleeping until
//! it); `throughput`, the GPU-time estimate below.
//!
//! Measures, in microseconds: `wall`, from the start of the call to GPU
//! completion (`metal`'s `render()` includes its copy of the target back
//! to the CPU; `metal_in_place` is `render_in_place` and its wait, with
//! no copy, timed when the renderer has it; the references have no
//! read-back); `cpu`, the calling thread's CPU time over the same span
//! (`CLOCK_THREAD_CPUTIME_ID`); `gpu`: for `metal`, the render command
//! buffers' `GPUEndTime - GPUStartTime` as its probe records them; for
//! `full` and `full-new` the measure is `gpu_render`, the render command
//! buffer, which also carries the flush's rasterize chain (one command
//! buffer per frame); for the references, wgpu gives no reliable per-frame
//! GPU time on this machine (research/gpu-2d-state-of-the-art.md 3.2),
//! so it is taken from throughput: `vello_hybrid`, 1 and 16 renders
//! encoded beforehand and submitted together, (T16 - T1) / 15; `vello`,
//! 1 and 16 `render_to_texture` calls back to back then one wait, (T16 -
//! T1) / 15, GPU-bound because its CPU part per call is below its GPU
//! part. Each figure has a fixed cost per command buffer in it.
//! `cpu_prepare`, `full-new` only: the calling thread's CPU time of the
//! frame's `prepare` calls alone (part of its `cpu`).
//!
//! Blocks and their order: a block is one (renderer, frame, cadence)
//! of a configuration. Its timed runs follow an untimed warm-up of the
//! same frame at the same cadence, so they are in that cadence's steady
//! clock state whatever ran before: back to back (and throughput), until
//! the median of the last [`WARM_WINDOW`] frames is within
//! [`WARM_TOLERANCE`] of the median of the ones before them, at least
//! [`WARM_MIN`] frames and [`WARM_MIN_TIME`] and at most [`WARM_MAX`]; paced, [`PACED_WARMUP`]
//! frames at the pace. A configuration's blocks run in a fixed order
//! (noted in the header), then all again in the reverse order. Each row
//! is the upper median, minimum and maximum of the union of the two
//! halves, `--runs` timed runs (31 by default) in each: with an even
//! count the upper of the two middle values, at the default the upper
//! median (the 32nd of 62). Added columns give the block's position in
//! each half, each half's median (a true median at the default odd
//! count of 31) and each half's warm-up, so a remaining dependence on
//! order shows in the data.
//!
//! Checks before anything is timed: `metal`'s bytes equal `cpu`'s for each
//! frame (`metal_in_place`'s `full-new` read from its target buffer); each reference's frame, read back, is compared with `cpu`'s by
//! the measure `spinext-simd/examples/timing.rs` uses for `vello_cpu`
//! (mean absolute difference per channel, largest, share of pixels with a
//! channel more than 16 apart) and must be within [`MAX_MEAN_DIFFERENCE`]
//! and [`MAX_FAR_PERCENT`], so a reference that draws something else is
//! not timed. The compute Vello writes straight (not premultiplied)
//! colour; its read-back is premultiplied before the comparison.

#[cfg(target_os = "macos")]
fn main() {
    imp::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("reference-timing: needs macOS and a Metal device");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::io::Read;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};
    use std::{env, fs};

    use spinext_core::{
        Color, Error, Fill, FillRule, Frame, Path, PathCommand, Point, PreparedFill, RasterId,
        Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_metal::renderer::{InPlace, MetalRenderer};
    use spinext_testkit::multiapp::{Config, Granularity, MultiApp, WINDOW_RADIUS};
    use spinext_testkit::scene::{FillId, SceneDesc, clip_fill, fill_bounds};
    use vello_common::kurbo::{self, Affine, BezPath};
    use vello_common::peniko;

    /// A back-to-back warm-up runs at least this many frames.
    const WARM_MIN: usize = 30;
    /// A back-to-back warm-up runs at least this long: frames are steady
    /// for a while on low clocks before the clocks rise, so a frame count
    /// alone can stop the warm-up on that plateau.
    const WARM_MIN_TIME: Duration = Duration::from_millis(500);
    /// A back-to-back warm-up stops after this even if not settled.
    const WARM_MAX: Duration = Duration::from_secs(2);
    /// The settling test compares the median of the last this many
    /// warm-up frames with that of the this many before them.
    const WARM_WINDOW: usize = 8;
    /// The settling test's relative tolerance.
    const WARM_TOLERANCE: f64 = 0.03;
    /// Paced frames before a paced block's timed runs.
    const PACED_WARMUP: usize = 30;
    /// Timed runs per measurement by default.
    const DEFAULT_RUNS: usize = 31;
    /// A child still running after this is killed and the run stops.
    const CHILD_TIMEOUT: Duration = Duration::from_secs(900);
    /// Seconds of rest before the first child, by default.
    const DEFAULT_PAUSE: u64 = 90;
    /// Seconds of rest before each child, by default.
    const DEFAULT_GAP: u64 = 2;
    /// The paced cadence's frame period.
    const PERIOD: Duration = Duration::from_micros(16_667);
    /// `metal`'s tile size (design/007's table is at T16).
    const TILE: TileSize = TileSize::T16;
    /// Renders per batch of the throughput estimate.
    const BATCH: usize = 16;
    /// A reference whose mean absolute difference per channel from
    /// `cpu`'s bytes exceeds this is not timed (`vello_cpu`: 0.32).
    const MAX_MEAN_DIFFERENCE: f64 = 1.0;
    /// A reference with more than this share of pixels (percent) with a
    /// channel more than 16 from `cpu`'s is not timed (`vello_cpu`: 0.84).
    const MAX_FAR_PERCENT: f64 = 2.0;
    /// The scenes.
    const SCENES: [&str; 6] = [
        "glyph",
        "line",
        "paragraph",
        "glyph-rounded",
        "line-rounded",
        "paragraph-rounded",
    ];
    /// The renderers.
    const RENDERERS: [&str; 3] = ["metal", "vello_hybrid", "vello"];
    /// The prefix of a child's data lines.
    const ROW: &str = "ROW\t";
    /// The prefix of a child's notes for the header.
    const NOTE: &str = "NOTE\t";
    /// The data file.
    const FILE: &str = "reference-timing.tsv";
    /// The file of every timed run's value, with `--samples`.
    const SAMPLES_FILE: &str = "samples.tsv";
    /// The prefix of a child's sample lines.
    const SAMPLE: &str = "SAMPLE\t";
    /// `QOS_CLASS_USER_INTERACTIVE` of `<sys/qos.h>`.
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;

    /// Whether this child prints every timed run's value.
    static SAMPLES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// Its columns and their meanings.
    const COLUMNS: [(&str, &str); 16] = [
        ("config", "the configuration's name, SCENE/RENDERER"),
        ("scene", "multi-app scene, 1280 x 800, synthetic glyphs"),
        (
            "renderer",
            "metal: MetalRenderer, render() with copy-back; metal_in_place: render_in_place and its wait, \
             no copy-back; vello_hybrid: vello_hybrid at the workspace's pin; vello: the compute Vello of \
             the same revision",
        ),
        (
            "frame",
            "full: full redraw from fills already prepared (paths retained, rasters not) (metal: all \
             fills, prepared once before timing, rasterized, then a whole-surface render; references: \
             recorded, flattening every path, and rendered; a reference retains nothing, so this is also \
             its retained frame and its frame in which every fill is new); full-new: metal and \
             metal_in_place, full redraw in which every fill is new: every fill prepared (flattened), \
             rasterized with one rasterize_all, to_frame, a whole-surface render to GPU completion \
             (metal with the copy back, metal_in_place without); the references' like-for-like frame is \
             their full; retained-whole: metal, render only, whole-surface damage; window: 640 x 400 damage (metal \
             retained; vello_hybrid: region render of the whole scene); window-culled: vello_hybrid region \
             render with the scene culled to the region by the caller",
        ),
        (
            "cadence",
            "b2b: back to back; 16.7ms: one frame every 16.7 ms; throughput: GPU time from batches",
        ),
        (
            "measure",
            "wall: call start to GPU completion; cpu: calling thread's CPU time; gpu: metal, its render \
             command buffers' GPUEndTime - GPUStartTime; references, (T16 - T1) / 15 of batched renders; \
             gpu_render: metal full and full-new, the render command buffer, which also carries the \
             flush's rasterize chain (one command buffer per frame); cpu_prepare: full-new, the calling \
             thread's CPU time of the prepare calls alone",
        ),
        ("instances", "instances in the frame"),
        ("runs", "timed runs, both halves together"),
        (
            "median_us",
            "upper median over the runs (the 32nd of 62 at the default runs), microseconds",
        ),
        ("min_us", "minimum"),
        ("max_us", "maximum"),
        (
            "order",
            "the block's position among its configuration's blocks, first half;second half (the second \
             half runs them in reverse)",
        ),
        (
            "median_first_us",
            "median of the first half's runs (a true median at the default 31)",
        ),
        (
            "median_second_us",
            "median of the second half's runs (a true median at the default 31)",
        ),
        (
            "warmup_frames",
            "untimed frames before the timed runs, first half;second half: b2b and throughput until the \
             median of the last 8 is within 3% of the 8 before, at least 30 and 0.5 s, at most 2 s; 16.7ms 30 \
             paced",
        ),
        (
            "warmup_capped",
            "whether the 2 s ceiling ended the warm-up, first half;second half",
        ),
    ];

    // --------------------------------------------------------- measuring

    /// The upper median, minimum and maximum of a measurement's timed
    /// runs: with an even count the median is the upper of the two middle
    /// values (the 32nd of 62 at the default runs).
    #[derive(Clone, Copy, Debug)]
    struct Stats {
        median: f64,
        min: f64,
        max: f64,
    }

    fn stats(mut v: Vec<f64>) -> Stats {
        assert!(!v.is_empty(), "no timed runs");
        v.sort_by(f64::total_cmp);
        Stats {
            median: v[v.len() / 2],
            min: v[0],
            max: v[v.len() - 1],
        }
    }

    /// The frame cadences.
    #[derive(Clone, Copy, Debug)]
    enum Cadence {
        BackToBack,
        Paced,
        Throughput,
    }

    impl Cadence {
        /// The cadences of single frames.
        const ALL: [Cadence; 2] = [Cadence::BackToBack, Cadence::Paced];

        fn name(self) -> &'static str {
            match self {
                Cadence::BackToBack => "b2b",
                Cadence::Paced => "16.7ms",
                Cadence::Throughput => "throughput",
            }
        }
    }

    /// One frame's measures: (name, microseconds).
    type Measures = Vec<(&'static str, f64)>;

    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }

    unsafe extern "C" {
        fn clock_gettime(clock: u32, tp: *mut Timespec) -> i32;
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        fn qos_class_self() -> u32;
    }

    /// The calling thread's quality-of-service class by its `<sys/qos.h>`
    /// name.
    fn qos_name() -> String {
        // SAFETY: no arguments; reads the calling thread's class.
        let class = unsafe { qos_class_self() };
        match class {
            0x21 => "QOS_CLASS_USER_INTERACTIVE".to_owned(),
            0x19 => "QOS_CLASS_USER_INITIATED".to_owned(),
            0x15 => "QOS_CLASS_DEFAULT".to_owned(),
            0x11 => "QOS_CLASS_UTILITY".to_owned(),
            0x09 => "QOS_CLASS_BACKGROUND".to_owned(),
            0x00 => "QOS_CLASS_UNSPECIFIED".to_owned(),
            other => format!("0x{other:x}"),
        }
    }

    /// Applies `--qos` to the calling thread: `interactive` sets
    /// `QOS_CLASS_USER_INTERACTIVE`, `default` changes nothing.
    fn set_qos(qos: &str) {
        match qos {
            "interactive" => {
                // SAFETY: a valid class and relative priority 0.
                let rc = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
                assert_eq!(rc, 0, "pthread_set_qos_class_self_np");
            }
            "default" => {}
            other => panic!("--qos {other}: interactive or default"),
        }
    }

    /// macOS's `CLOCK_THREAD_CPUTIME_ID`.
    const CLOCK_THREAD_CPUTIME_ID: u32 = 16;

    /// The calling thread's CPU time in microseconds.
    fn thread_cpu_us() -> f64 {
        let mut t = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `t` is a valid, writable timespec for the call.
        let rc = unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut t) };
        assert_eq!(rc, 0, "clock_gettime(CLOCK_THREAD_CPUTIME_ID)");
        t.tv_sec as f64 * 1e6 + t.tv_nsec as f64 / 1e3
    }

    /// The start of a timed span: wall clock and thread CPU time.
    struct Clock {
        wall: Instant,
        cpu: f64,
    }

    impl Clock {
        fn start() -> Self {
            Clock {
                wall: Instant::now(),
                cpu: thread_cpu_us(),
            }
        }

        /// `wall` and `cpu` since the start.
        fn stop(&self) -> Measures {
            let cpu = thread_cpu_us() - self.cpu;
            vec![
                ("wall", self.wall.elapsed().as_secs_f64() * 1e6),
                ("cpu", cpu),
            ]
        }
    }

    type Setup<'a, S> = Box<dyn FnMut(&mut S) + 'a>;
    type Body<'a, S> = Box<dyn FnMut(&mut S) -> Measures + 'a>;

    /// One (renderer, frame, cadence) of a configuration: `setup` (not
    /// timed) then `body` per frame.
    struct Block<'a, S> {
        renderer: &'static str,
        frame: &'static str,
        cadence: Cadence,
        setup: Setup<'a, S>,
        body: Body<'a, S>,
    }

    impl<'a, S> Block<'a, S> {
        fn new(
            renderer: &'static str,
            frame: &'static str,
            cadence: Cadence,
            body: impl FnMut(&mut S) -> Measures + 'a,
        ) -> Self {
            Block {
                renderer,
                frame,
                cadence,
                setup: Box::new(|_| {}),
                body: Box::new(body),
            }
        }

        fn with_setup(mut self, setup: impl FnMut(&mut S) + 'a) -> Self {
            self.setup = Box::new(setup);
            self
        }

        fn label(&self) -> String {
            format!("{}/{}/{}", self.renderer, self.frame, self.cadence.name())
        }
    }

    /// One half's run of a block.
    struct Half {
        samples: Vec<(&'static str, Vec<f64>)>,
        warmup: usize,
        capped: bool,
    }

    /// The median of `v`; with an even count, the upper of the two
    /// middle values (the upper median).
    fn median(v: &[f64]) -> f64 {
        let mut v = v.to_vec();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    }

    /// Warms `b` up (see the module's documentation), then runs it `runs`
    /// times timed. Paced, each `body` starts at a deadline 16.7 ms after
    /// the previous start, after `setup`; the pace carries on from the
    /// warm-up into the timed runs.
    fn run_block<S>(state: &mut S, b: &mut Block<'_, S>, runs: usize) -> Half {
        let paced = matches!(b.cadence, Cadence::Paced);
        let mut deadline = Instant::now();
        // One frame: its measures and the body's wall time in seconds.
        let mut frame = |state: &mut S| {
            (b.setup)(state);
            if paced {
                let now = Instant::now();
                if deadline > now {
                    thread::sleep(deadline - now);
                }
            }
            deadline = Instant::now() + PERIOD;
            let t = Instant::now();
            let m = objc2::rc::autoreleasepool(|_| (b.body)(state));
            (m, t.elapsed().as_secs_f64())
        };
        let mut capped = false;
        let warmup = if paced {
            for _ in 0..PACED_WARMUP {
                frame(state);
            }
            PACED_WARMUP
        } else {
            let start = Instant::now();
            let mut times = Vec::new();
            loop {
                times.push(frame(state).1);
                let n = times.len();
                if n >= WARM_MIN.max(2 * WARM_WINDOW) && start.elapsed() >= WARM_MIN_TIME {
                    let last = median(&times[n - WARM_WINDOW..]);
                    let before = median(&times[n - 2 * WARM_WINDOW..n - WARM_WINDOW]);
                    if (last - before).abs() <= WARM_TOLERANCE * before {
                        break;
                    }
                }
                if start.elapsed() >= WARM_MAX {
                    capped = true;
                    break;
                }
            }
            times.len()
        };
        let mut samples: Vec<(&'static str, Vec<f64>)> = Vec::new();
        for _ in 0..runs {
            for (name, v) in frame(state).0 {
                match samples.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, list)) => list.push(v),
                    None => samples.push((name, vec![v])),
                }
            }
        }
        Half {
            samples,
            warmup,
            capped,
        }
    }

    /// Where a child's rows go: the fields every row of it shares.
    struct Out<'a> {
        config: &'a str,
        scene: &'a str,
        instances: usize,
        runs: usize,
    }

    /// Runs `blocks` in order, then in reverse, and writes a row per
    /// block and measure over both halves, and a note of the order.
    fn run_blocks<S>(state: &mut S, mut blocks: Vec<Block<'_, S>>, out: &Out) {
        let n = blocks.len();
        let order: Vec<String> = blocks
            .iter()
            .enumerate()
            .map(|(i, b)| format!("{} {}", i + 1, b.label()))
            .collect();
        note(&format!(
            "order of {}'s blocks in the first half (the second half runs them in reverse): {}",
            out.config,
            order.join(", ")
        ));
        let mut first = Vec::with_capacity(n);
        for b in &mut blocks {
            first.push(run_block(state, b, out.runs));
        }
        let mut second: Vec<Half> = Vec::with_capacity(n);
        for b in blocks.iter_mut().rev() {
            second.push(run_block(state, b, out.runs));
        }
        second.reverse();
        if SAMPLES.load(std::sync::atomic::Ordering::Relaxed) {
            for ((b, h1), h2) in blocks.iter().zip(&first).zip(&second) {
                for (half, h) in [(1, h1), (2, h2)] {
                    for (measure, v) in &h.samples {
                        let values: Vec<String> = v.iter().map(|x| format!("{x:.3}")).collect();
                        println!(
                            "{SAMPLE}{}\t{}\t{}\t{}\t{measure}\t{half}\t{}",
                            out.config,
                            b.renderer,
                            b.frame,
                            b.cadence.name(),
                            values.join(",")
                        );
                    }
                }
            }
        }
        let yn = |c: bool| if c { "yes" } else { "no" };
        for (i, ((b, h1), h2)) in blocks.iter().zip(&first).zip(&second).enumerate() {
            for (measure, v1) in &h1.samples {
                let v2 = &h2
                    .samples
                    .iter()
                    .find(|(m, _)| m == measure)
                    .expect("both halves have each measure")
                    .1;
                let all: Vec<f64> = v1.iter().chain(v2).copied().collect();
                let runs = all.len();
                let s = stats(all);
                println!(
                    "{ROW}{}\t{}\t{}\t{}\t{}\t{measure}\t{}\t{runs}\t{:.3}\t{:.3}\t{:.3}\t{};{}\t{:.3}\t{:.3}\t{};{}\t{};{}",
                    out.config,
                    out.scene,
                    b.renderer,
                    b.frame,
                    b.cadence.name(),
                    out.instances,
                    s.median,
                    s.min,
                    s.max,
                    i + 1,
                    n - i,
                    median(v1),
                    median(v2),
                    h1.warmup,
                    h2.warmup,
                    yn(h1.capped),
                    yn(h2.capped),
                );
            }
        }
    }

    fn note(text: &str) {
        println!("{NOTE}{text}");
    }

    // ------------------------------------------------------------ scenes

    /// A multi-app scene, `glyph` or `glyph-rounded` and so on.
    fn multiapp(name: &str) -> SceneDesc {
        let (g, rounded) = match name.strip_suffix("-rounded") {
            Some(g) => (g, true),
            None => (name, false),
        };
        let granularity = match g {
            "glyph" => Granularity::Glyph,
            "line" => Granularity::Line,
            "paragraph" => Granularity::Paragraph,
            other => panic!("no scene {other}"),
        };
        let mut app = MultiApp::new(Config {
            granularity,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font file");
        app.set_window_radius(rounded.then_some(WINDOW_RADIUS));
        app.scene().0
    }

    /// The 640 × 400 damage of `spinext-simd`'s timing (its "window").
    fn window_damage(size: SurfaceSize) -> Rect {
        let (w, h) = (size.width as i32, size.height as i32);
        Rect::new(w / 3 + 1, h / 3 + 1, w / 3 + 1 + w / 2, h / 3 + 1 + h / 2)
    }

    fn with_damage(desc: &SceneDesc, damage: Rect) -> SceneDesc {
        let mut d = desc.clone();
        d.frame.damage = vec![damage];
        d
    }

    fn prepared(desc: &SceneDesc) -> Vec<(FillId, PreparedFill)> {
        desc.fills
            .iter()
            .map(|(&id, fill)| (id, spinext_core::prepare(fill).expect("prepares")))
            .collect()
    }

    /// Every fill rasterized on `r` with one `rasterize_all`.
    fn rasterize(
        r: &mut impl Renderer,
        ids: &[FillId],
        list: &[PreparedFill],
    ) -> BTreeMap<FillId, RasterId> {
        let rasters = r.rasterize_all(list).expect("rasterizes");
        ids.iter().copied().zip(rasters).collect()
    }

    fn render_once(r: &mut impl Renderer, frame: &Frame) -> Vec<u8> {
        let mut target = Target::new(frame.size);
        r.render(frame, TILE, &mut target).expect("renders");
        target.into_bytes()
    }

    /// `cpu`'s bytes for the scene with whole-surface damage and with the
    /// window damage, each on a (0, 0, 0, 0) target.
    fn cpu_bytes(whole: &SceneDesc, window: &SceneDesc) -> (Vec<u8>, Vec<u8>) {
        let fills = prepared(whole);
        let ids: Vec<FillId> = fills.iter().map(|(id, _)| *id).collect();
        let list: Vec<PreparedFill> = fills.into_iter().map(|(_, f)| f).collect();
        let mut cpu = CpuRenderer::new();
        let rasters = rasterize(&mut cpu, &ids, &list);
        let a = render_once(&mut cpu, &whole.to_frame(&rasters).expect("a frame"));
        let b = render_once(&mut cpu, &window.to_frame(&rasters).expect("a frame"));
        (a, b)
    }

    /// Panics unless `got` equals `cpu`'s bytes.
    fn check_equal(who: &str, config: &str, frame: &str, got: &[u8], cpu: &[u8]) {
        if got != cpu {
            let i = got.iter().zip(cpu).position(|(a, b)| a != b).unwrap_or(0);
            panic!(
                "CHECK FAILED: {who} differs from cpu on {config}, frame {frame}, at byte {i} \
                 (pixel {}); not timed",
                i / 4
            );
        }
    }

    /// Compares `got` with `cpu`'s bytes by `spinext-simd`'s measure for
    /// `vello_cpu`, notes the result, and panics outside the bounds.
    fn check_close(who: &str, config: &str, frame: &str, got: &[u8], cpu: &[u8]) {
        assert_eq!(got.len(), cpu.len(), "{who}: frame size");
        let mut sum = 0u64;
        let mut max = 0u8;
        let mut far = 0usize;
        for (a, b) in got.as_chunks::<4>().0.iter().zip(cpu.as_chunks::<4>().0) {
            let mut pixel_max = 0;
            for (x, y) in a.iter().zip(b) {
                let d = x.abs_diff(*y);
                sum += u64::from(d);
                pixel_max = pixel_max.max(d);
            }
            max = max.max(pixel_max);
            if pixel_max > 16 {
                far += 1;
            }
        }
        let mean = sum as f64 / got.len() as f64;
        let far_percent = 100.0 * far as f64 / (got.len() / 4) as f64;
        let text = format!(
            "{who} vs cpu, {config} {frame}: mean |difference| per channel {mean:.3}, largest {max}, \
             pixels with a channel more than 16 apart {far_percent:.3}%"
        );
        if mean > MAX_MEAN_DIFFERENCE || far_percent > MAX_FAR_PERCENT {
            panic!(
                "CHECK FAILED: {text}; bounds {MAX_MEAN_DIFFERENCE} and {MAX_FAR_PERCENT}%; not timed"
            );
        }
        note(&text);
    }

    // ------------------------------------------------------------- metal

    /// Stand-ins chosen by method resolution only when `MetalRenderer`
    /// has no inherent `render_in_place`, or its result no inherent
    /// `wait`: an inherent method of the same name is always preferred
    /// over a trait's. Either stand-in records that it ran, and the
    /// in-place rows are then not written.
    #[allow(dead_code)]
    mod fallback {
        use super::{Cell, Error, Frame, MetalRenderer, TileSize};

        thread_local! {
            /// Set when a stand-in ran.
            pub static USED: Cell<bool> = const { Cell::new(false) };
        }

        /// What the stand-in `render_in_place` returns.
        pub struct Missing;

        pub trait RenderInPlace {
            fn render_in_place<D>(
                &mut self,
                frame: &Frame,
                tile: TileSize,
                damage: D,
            ) -> Result<Missing, Error>;
        }

        impl RenderInPlace for MetalRenderer {
            fn render_in_place<D>(
                &mut self,
                _frame: &Frame,
                _tile: TileSize,
                _damage: D,
            ) -> Result<Missing, Error> {
                USED.set(true);
                Ok(Missing)
            }
        }

        pub trait Wait {
            fn wait(&mut self);
        }

        impl<T> Wait for T {
            fn wait(&mut self) {
                USED.set(true);
            }
        }
    }

    /// One `render_in_place` of `frame` and its wait; false if the
    /// renderer has no such entry point (or its result no `wait`).
    // The result of `wait` is whatever the resolved method returns.
    #[allow(
        unused_imports,
        unused_mut,
        unused_must_use,
        clippy::let_unit_value,
        clippy::unit_arg
    )]
    fn in_place(r: &mut MetalRenderer, frame: &Frame) -> bool {
        use fallback::{RenderInPlace as _, Wait as _};
        fallback::USED.set(false);
        let mut done = r
            .render_in_place(frame, TILE, &frame.damage)
            .expect("renders in place");
        let waited = done.wait();
        std::hint::black_box(&waited);
        !fallback::USED.get()
    }

    /// The GPU time of the render command buffers the probe recorded
    /// since the last call, in microseconds; `None` if none.
    fn probe_gpu_us(r: &mut MetalRenderer) -> Option<f64> {
        let passes = r.take_render_times();
        (!passes.is_empty()).then(|| passes.iter().map(|p| p.gpu_seconds).sum::<f64>() * 1e6)
    }

    /// `metal`'s timing state.
    struct Metal {
        r: MetalRenderer,
        ids: Vec<FillId>,
        list: Vec<PreparedFill>,
        /// The scene's fills in `ids`' order, for `full-new`.
        fills: Vec<std::sync::Arc<Fill>>,
        /// The last `full-new` frame's prepared fills, kept so that they
        /// are dropped outside the timed region.
        fresh: Vec<PreparedFill>,
        rasters: BTreeMap<FillId, RasterId>,
        target: Target,
        /// The retained frames' scenes: whole-surface and window damage.
        descs: [SceneDesc; 2],
        /// Their frames over `rasters`; empty when `rasters` changed.
        frames: Vec<Frame>,
    }

    impl Metal {
        /// Releases every raster (not timed by the callers).
        fn release_all(&mut self) {
            for (_, id) in std::mem::take(&mut self.rasters) {
                self.r.release(id).expect("releases");
            }
            self.frames.clear();
            self.r.take_render_times();
        }

        /// Makes the retained frames over the current rasters if they
        /// changed (not timed by the callers).
        fn ensure_frames(&mut self) {
            if self.frames.is_empty() {
                self.frames = self
                    .descs
                    .iter()
                    .map(|d| d.to_frame(&self.rasters).expect("a frame"))
                    .collect();
            }
        }

        /// A retained render of retained frame `i`, by `render` or, with
        /// `in_place`, by `render_in_place`.
        fn retained_frame(&mut self, i: usize, in_place: bool) -> Measures {
            let frames = std::mem::take(&mut self.frames);
            let m = if in_place {
                self.retained_in_place(&frames[i])
            } else {
                self.retained(&frames[i])
            };
            self.frames = frames;
            m
        }

        /// A full redraw into `self.target`; its measures.
        fn full(&mut self, whole: &SceneDesc) -> Measures {
            let clock = Clock::start();
            self.rasters = rasterize(&mut self.r, &self.ids, &self.list);
            let frame = whole.to_frame(&self.rasters).expect("a frame");
            self.r
                .render(&frame, TILE, &mut self.target)
                .expect("renders");
            let mut m = clock.stop();
            if let Some(g) = probe_gpu_us(&mut self.r) {
                m.push(("gpu_render", g));
            }
            m
        }

        /// A full redraw in which every fill is new: every fill prepared,
        /// rasterized with one `rasterize_all`, the frame built and
        /// rendered over the whole surface, by `render()` into
        /// `self.target` or, with `in_place`, by `render_in_place` and its
        /// wait. Its measures, and the in-place render (dropped by the
        /// caller after the timed region).
        fn full_new(&mut self, whole: &SceneDesc, in_place: bool) -> (Measures, Option<InPlace>) {
            let clock = Clock::start();
            let list: Vec<PreparedFill> = self
                .fills
                .iter()
                .map(|f| spinext_core::prepare(f).expect("prepares"))
                .collect();
            let cpu_prepare = thread_cpu_us() - clock.cpu;
            self.rasters = rasterize(&mut self.r, &self.ids, &list);
            let frame = whole.to_frame(&self.rasters).expect("a frame");
            let done = if in_place {
                let done = self
                    .r
                    .render_in_place(&frame, TILE, &frame.damage)
                    .expect("renders in place");
                done.wait();
                Some(done)
            } else {
                self.r
                    .render(&frame, TILE, &mut self.target)
                    .expect("renders");
                None
            };
            let mut m = clock.stop();
            m.push(("cpu_prepare", cpu_prepare));
            if let Some(g) = probe_gpu_us(&mut self.r) {
                m.push(("gpu_render", g));
            }
            self.fresh = list;
            (m, done)
        }

        /// A retained render of `frame` into `self.target`.
        fn retained(&mut self, frame: &Frame) -> Measures {
            let clock = Clock::start();
            self.r
                .render(frame, TILE, &mut self.target)
                .expect("renders");
            let mut m = clock.stop();
            if let Some(g) = probe_gpu_us(&mut self.r) {
                m.push(("gpu", g));
            }
            m
        }

        /// A retained `render_in_place` of `frame` and its wait.
        fn retained_in_place(&mut self, frame: &Frame) -> Measures {
            let clock = Clock::start();
            assert!(in_place(&mut self.r, frame), "render_in_place vanished");
            let mut m = clock.stop();
            if let Some(g) = probe_gpu_us(&mut self.r) {
                m.push(("gpu", g));
            }
            m
        }
    }

    fn metal_child(config: &str, scene: &str, runs: usize) {
        let desc = multiapp(scene);
        let size = desc.frame.size;
        let whole_desc = with_damage(&desc, Rect::of_surface(size));
        let window_desc = with_damage(&desc, window_damage(size));
        let (cpu_whole, cpu_window) = cpu_bytes(&whole_desc, &window_desc);
        let fills = prepared(&desc);
        let mut m = Metal {
            r: MetalRenderer::new().expect("a Metal device"),
            ids: fills.iter().map(|(id, _)| *id).collect(),
            list: fills.into_iter().map(|(_, f)| f).collect(),
            fills: desc.fills.values().cloned().collect(),
            fresh: Vec::new(),
            rasters: BTreeMap::new(),
            target: Target::new(size),
            descs: [whole_desc.clone(), window_desc.clone()],
            frames: Vec::new(),
        };
        m.r.set_probe(false).expect("a probe");

        // The checks: a full redraw, then retained renders, equal cpu's.
        m.full(&whole_desc);
        check_equal("metal", config, "full", m.target.as_bytes(), &cpu_whole);
        let whole = whole_desc.to_frame(&m.rasters).expect("a frame");
        let window = window_desc.to_frame(&m.rasters).expect("a frame");
        for (name, frame, cpu) in [
            ("retained-whole", &whole, &cpu_whole),
            ("window", &window, &cpu_window),
        ] {
            m.target = Target::new(size);
            m.retained(frame);
            check_equal("metal", config, name, m.target.as_bytes(), cpu);
        }
        let has_in_place = in_place(&mut m.r, &whole);
        m.r.take_render_times();
        if !has_in_place {
            note(
                "metal_in_place: MetalRenderer has no render_in_place (with a wait) at this commit; not timed",
            );
        }
        // The full-new checks: with the copy back, then in place.
        m.release_all();
        m.target = Target::new(size);
        m.full_new(&whole_desc, false);
        check_equal("metal", config, "full-new", m.target.as_bytes(), &cpu_whole);
        if has_in_place {
            m.release_all();
            let (_, done) = m.full_new(&whole_desc, true);
            let pixels = done.expect("an in-place render").pixels();
            check_equal("metal_in_place", config, "full-new", &pixels, &cpu_whole);
        }
        m.r.take_render_times();
        eprintln!("{config}: checked; timing");

        let out = Out {
            config,
            scene,
            instances: desc.frame.instances.len(),
            runs,
        };
        let wd = &whole_desc;
        let mut blocks: Vec<Block<'_, Metal>> = Vec::new();
        for cadence in Cadence::ALL {
            blocks.push(
                Block::new("metal", "full", cadence, move |m: &mut Metal| m.full(wd)).with_setup(
                    move |m: &mut Metal| {
                        m.release_all();
                        m.target = Target::new(size);
                    },
                ),
            );
        }
        for (renderer, in_place) in [("metal", false), ("metal_in_place", true)] {
            if in_place && !has_in_place {
                continue;
            }
            for cadence in Cadence::ALL {
                blocks.push(
                    Block::new(renderer, "full-new", cadence, move |m: &mut Metal| {
                        m.full_new(wd, in_place).0
                    })
                    .with_setup(move |m: &mut Metal| {
                        m.release_all();
                        m.target = Target::new(size);
                    }),
                );
            }
        }
        for (i, name) in ["retained-whole", "window"].into_iter().enumerate() {
            for cadence in Cadence::ALL {
                blocks.push(
                    Block::new("metal", name, cadence, move |m: &mut Metal| {
                        m.retained_frame(i, false)
                    })
                    .with_setup(Metal::ensure_frames),
                );
                if has_in_place {
                    blocks.push(
                        Block::new("metal_in_place", name, cadence, move |m: &mut Metal| {
                            m.retained_frame(i, true)
                        })
                        .with_setup(Metal::ensure_frames),
                    );
                }
            }
        }
        run_blocks(&mut m, blocks, &out);
    }

    // ------------------------------------------------- the references' scene

    type VelloColor = vello_common::color::AlphaColor<vello_common::color::Srgb>;

    /// Straight (not premultiplied) colour of an instance; `None` when it
    /// draws nothing.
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

    /// Instance `k`'s clip rectangle when it cuts into the instance's
    /// bounds.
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

    /// One drawing call of a translated frame.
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
            /// Device bounds of the instance, for the caller's culling.
            bounds: Option<Rect>,
        },
    }

    /// A frame translated as `spinext-simd`'s timing translates it for
    /// `vello_cpu`: one path per fill, the background as a rectangle over
    /// the surface, groups as layers.
    struct VScene {
        paths: Vec<BezPath>,
        background: Option<VelloColor>,
        ops: Vec<Op>,
    }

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
            let bounds = fill_bounds(fill).map(|b| {
                Rect::new(
                    b.x0 + inst.dx,
                    b.y0 + inst.dy,
                    b.x1 + inst.dx,
                    b.y1 + inst.dy,
                )
            });
            ops.push(Op::Draw {
                path: index[&inst.fill],
                transform: affine(fill, inst.dx, inst.dy),
                rule: rule(fill.rule),
                color: VelloColor::new([r, g, b, a]),
                clip: cutting_clip(desc, k).map(kurbo_rect),
                bounds,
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

    fn intersects(a: &Rect, b: &Rect) -> bool {
        a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
    }

    // ----------------------------------------------------------------- wgpu

    struct Gpu {
        device: wgpu::Device,
        queue: wgpu::Queue,
    }

    fn gpu() -> Gpu {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::METAL;
        desc.flags = wgpu::InstanceFlags::empty();
        let instance = wgpu::Instance::new(desc);
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("a wgpu adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("a wgpu device");
        Gpu { device, queue }
    }

    impl Gpu {
        fn wait(&self) {
            self.device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("the GPU completes");
        }

        fn texture(&self, size: SurfaceSize, usage: wgpu::TextureUsages) -> wgpu::Texture {
            self.device.create_texture(&wgpu::TextureDescriptor {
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
                usage: usage | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        }

        /// The texture's bytes, row by row (not timed).
        fn read_back(&self, texture: &wgpu::Texture, size: SurfaceSize) -> Vec<u8> {
            let row = size.width * 4;
            let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(padded) * u64::from(size.height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded),
                        rows_per_image: None,
                    },
                },
                wgpu::Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
            );
            self.queue.submit([encoder.finish()]);
            let slice = buffer.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            self.wait();
            let data = slice.get_mapped_range();
            let mut out = Vec::with_capacity((row * size.height) as usize);
            for y in 0..size.height as usize {
                let s = y * padded as usize;
                out.extend_from_slice(&data[s..s + row as usize]);
            }
            out
        }
    }

    /// A block of GPU-time estimates per frame, (T16 - T1) / 15, from
    /// `timed(state, n)`, the wall time of n frames ending in one wait.
    fn throughput<'a, S>(
        renderer: &'static str,
        frame: &'static str,
        mut timed: impl FnMut(&mut S, usize) -> f64 + 'a,
    ) -> Block<'a, S> {
        Block::new(renderer, frame, Cadence::Throughput, move |s: &mut S| {
            let t1 = timed(s, 1);
            let tn = timed(s, BATCH);
            vec![("gpu", (tn - t1) / (BATCH - 1) as f64)]
        })
    }

    // --------------------------------------------------------- vello_hybrid

    /// How a `vello_hybrid` frame is made.
    #[derive(Clone, Copy)]
    struct Case {
        name: &'static str,
        region: Option<Rect>,
        cull: bool,
    }

    struct Hybrid {
        g: Gpu,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        renderer: vello_hybrid::Renderer,
        resources: vello_hybrid::Resources,
        scene: vello_hybrid::Scene,
        vs: VScene,
        size: SurfaceSize,
    }

    impl Hybrid {
        /// Records the frame: with `cull`, only the instances meeting the
        /// region, under a clip rectangle of it.
        fn record(&mut self, cull: Option<Rect>) {
            let ctx = &mut self.scene;
            let s = &self.vs;
            ctx.reset();
            if let Some(r) = cull {
                ctx.set_transform(Affine::IDENTITY);
                ctx.push_clip_rect(&kurbo_rect(r));
            }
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
                        bounds,
                    } => {
                        if let (Some(c), Some(b)) = (cull, bounds)
                            && !intersects(&c, b)
                        {
                            continue;
                        }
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
            if cull.is_some() {
                ctx.pop_clip_path();
            }
        }

        /// Encodes a render of the recorded scene.
        fn encode(&mut self, region: Option<Rect>) -> wgpu::CommandBuffer {
            let mut encoder = self
                .g
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            let rects;
            let (clear, render_region) = match region {
                None => (
                    vello_hybrid::ClearSettings::default(),
                    vello_hybrid::RenderRegion::Full,
                ),
                Some(r) => {
                    let u = |v: i32| u16::try_from(v).expect("in the surface");
                    rects = [vello_hybrid::RectU16 {
                        x0: u(r.x0),
                        y0: u(r.y0),
                        x1: u(r.x1),
                        y1: u(r.y1),
                    }];
                    (
                        vello_hybrid::ClearSettings::DontClear,
                        vello_hybrid::RenderRegion::Rects(&rects),
                    )
                }
            };
            self.renderer
                .render(
                    &self.scene,
                    &mut self.resources,
                    &self.g.device,
                    &self.g.queue,
                    &mut encoder,
                    &vello_hybrid::RenderSize {
                        width: self.size.width,
                        height: self.size.height,
                    },
                    &self.view,
                    &vello_hybrid::TextureBindings::new(),
                    clear,
                    render_region,
                )
                .expect("vello_hybrid renders");
            encoder.finish()
        }

        /// One frame of `case`, recorded, rendered and waited for.
        fn frame(&mut self, case: Case) -> Measures {
            let clock = Clock::start();
            self.record(if case.cull { case.region } else { None });
            let cb = self.encode(case.region);
            self.g.queue.submit([cb]);
            self.g.wait();
            clock.stop()
        }

        /// The wall time of `n` renders of `case`, encoded beforehand and
        /// submitted together, to completion.
        fn batch(&mut self, case: Case, n: usize) -> f64 {
            self.record(if case.cull { case.region } else { None });
            let cbs: Vec<_> = (0..n).map(|_| self.encode(case.region)).collect();
            let t = Instant::now();
            self.g.queue.submit(cbs);
            self.g.wait();
            t.elapsed().as_secs_f64() * 1e6
        }
    }

    /// The bytes of `r` in a frame of `size`, row by row.
    fn crop(bytes: &[u8], size: SurfaceSize, r: Rect) -> Vec<u8> {
        let w = size.width as usize * 4;
        (r.y0 as usize..r.y1 as usize)
            .flat_map(|y| &bytes[y * w + r.x0 as usize * 4..y * w + r.x1 as usize * 4])
            .copied()
            .collect()
    }

    fn hybrid_child(config: &str, scene: &str, runs: usize) {
        let desc = multiapp(scene);
        let size = desc.frame.size;
        let window = window_damage(size);
        let (cpu_whole, _) = cpu_bytes(
            &with_damage(&desc, Rect::of_surface(size)),
            &with_damage(&desc, window),
        );
        let g = gpu();
        let texture = g.texture(size, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (renderer, resources) = vello_hybrid::Renderer::new(
            &g.device,
            &vello_hybrid::RenderTargetConfig {
                format: wgpu::TextureFormat::Rgba8Unorm,
                width: size.width,
                height: size.height,
            },
        );
        let mut h = Hybrid {
            g,
            texture,
            view,
            renderer,
            resources,
            scene: vello_hybrid::Scene::new(
                u16::try_from(size.width).expect("width"),
                u16::try_from(size.height).expect("height"),
            ),
            vs: vscene(&desc),
            size,
        };
        let full = Case {
            name: "full",
            region: None,
            cull: false,
        };
        let cases = [
            full,
            Case {
                name: "window",
                region: Some(window),
                cull: false,
            },
            Case {
                name: "window-culled",
                region: Some(window),
                cull: true,
            },
        ];

        // The checks: the full frame is close to cpu's; each region,
        // drawn into a texture an empty full frame cleared, is close to
        // cpu's frame inside the region.
        for case in cases {
            h.scene.reset();
            let cb = h.encode(None);
            h.g.queue.submit([cb]);
            h.g.wait();
            h.frame(case);
            let got = h.g.read_back(&h.texture, size);
            match case.region {
                None => check_close("vello_hybrid", config, case.name, &got, &cpu_whole),
                Some(r) => check_close(
                    "vello_hybrid",
                    config,
                    case.name,
                    &crop(&got, size, r),
                    &crop(&cpu_whole, size, r),
                ),
            }
        }
        eprintln!("{config}: checked; timing");

        let out = Out {
            config,
            scene,
            instances: desc.frame.instances.len(),
            runs,
        };
        let mut blocks: Vec<Block<'_, Hybrid>> = Vec::new();
        for case in cases {
            for cadence in Cadence::ALL {
                blocks.push(Block::new(
                    "vello_hybrid",
                    case.name,
                    cadence,
                    move |h: &mut Hybrid| h.frame(case),
                ));
            }
            blocks.push(throughput(
                "vello_hybrid",
                case.name,
                move |h: &mut Hybrid, n| h.batch(case, n),
            ));
        }
        run_blocks(&mut h, blocks, &out);
    }

    // --------------------------------------------------------------- vello

    struct Compute {
        g: Gpu,
        view: wgpu::TextureView,
        renderer: vello::Renderer,
        scene: vello::Scene,
        vs: VScene,
        params: vello::RenderParams,
        size: SurfaceSize,
    }

    impl Compute {
        fn record(&mut self) {
            use vello::peniko::{BlendMode, Color as VColor};
            let col = |c: &VelloColor| VColor::new(c.components);
            let sc = &mut self.scene;
            let s = &self.vs;
            let surface = kurbo_rect(Rect::of_surface(self.size));
            sc.reset();
            if let Some(bg) = &s.background {
                sc.fill(
                    peniko::Fill::NonZero,
                    Affine::IDENTITY,
                    col(bg),
                    None,
                    &surface,
                );
            }
            for op in &s.ops {
                match op {
                    Op::Push { clip, opacity } => match clip {
                        Some((path, transform, r)) => {
                            sc.push_layer(
                                *r,
                                BlendMode::default(),
                                *opacity,
                                *transform,
                                &s.paths[*path],
                            );
                        }
                        None => sc.push_layer(
                            peniko::Fill::NonZero,
                            BlendMode::default(),
                            *opacity,
                            Affine::IDENTITY,
                            &surface,
                        ),
                    },
                    Op::Pop => sc.pop_layer(),
                    Op::Draw {
                        path,
                        transform,
                        rule,
                        color,
                        clip,
                        ..
                    } => {
                        if let Some(rect) = clip {
                            sc.push_clip_layer(peniko::Fill::NonZero, Affine::IDENTITY, rect);
                        }
                        sc.fill(*rule, *transform, col(color), None, &s.paths[*path]);
                        if clip.is_some() {
                            sc.pop_layer();
                        }
                    }
                }
            }
        }

        fn render(&mut self) {
            self.renderer
                .render_to_texture(
                    &self.g.device,
                    &self.g.queue,
                    &self.scene,
                    &self.view,
                    &self.params,
                )
                .expect("vello renders");
        }

        /// One full frame, recorded, rendered and waited for.
        fn frame(&mut self) -> Measures {
            let clock = Clock::start();
            self.record();
            self.render();
            self.g.wait();
            clock.stop()
        }

        /// The wall time of `n` renders back to back, then one wait.
        fn batch(&mut self, n: usize) -> f64 {
            let t = Instant::now();
            for _ in 0..n {
                self.render();
            }
            self.g.wait();
            t.elapsed().as_secs_f64() * 1e6
        }
    }

    /// Premultiplies straight RGBA bytes, rounding to nearest.
    fn premultiply(bytes: &mut [u8]) {
        for px in bytes.as_chunks_mut::<4>().0 {
            let a = u32::from(px[3]);
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
    }

    fn vello_child(config: &str, scene: &str, runs: usize) {
        let desc = multiapp(scene);
        let size = desc.frame.size;
        let (cpu_whole, _) = cpu_bytes(
            &with_damage(&desc, Rect::of_surface(size)),
            &with_damage(&desc, window_damage(size)),
        );
        let g = gpu();
        let texture = g.texture(size, wgpu::TextureUsages::STORAGE_BINDING);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let renderer = vello::Renderer::new(
            &g.device,
            vello::RendererOptions {
                antialiasing_support: vello::AaSupport {
                    area: true,
                    msaa8: false,
                    msaa16: false,
                },
                ..Default::default()
            },
        )
        .expect("a vello renderer");
        let mut c = Compute {
            g,
            view,
            renderer,
            scene: vello::Scene::new(),
            vs: vscene(&desc),
            params: vello::RenderParams {
                base_color: vello::peniko::Color::TRANSPARENT,
                width: size.width,
                height: size.height,
                antialiasing_method: vello::AaConfig::Area,
            },
            size,
        };
        c.frame();
        let mut got = c.g.read_back(&texture, size);
        premultiply(&mut got);
        check_close("vello", config, "full", &got, &cpu_whole);
        eprintln!("{config}: checked; timing");

        let out = Out {
            config,
            scene,
            instances: desc.frame.instances.len(),
            runs,
        };
        let mut blocks: Vec<Block<'_, Compute>> = Cadence::ALL
            .into_iter()
            .map(|cadence| Block::new("vello", "full", cadence, Compute::frame))
            .collect();
        blocks.push(throughput("vello", "full", |c: &mut Compute, n| c.batch(n)));
        run_blocks(&mut c, blocks, &out);
    }

    fn child(args: &[String]) {
        let runs: usize = args[0].parse().expect("runs");
        let config = &args[1];
        set_qos(&args[2]);
        SAMPLES.store(args[3] == "1", std::sync::atomic::Ordering::Relaxed);
        note(&format!(
            "measuring thread's QoS class (qos_class_self) in the children: {}",
            qos_name()
        ));
        let (scene, renderer) = config.split_once('/').expect("SCENE/RENDERER");
        match renderer {
            "metal" => metal_child(config, scene, runs),
            "vello_hybrid" => hybrid_child(config, scene, runs),
            "vello" => vello_child(config, scene, runs),
            other => panic!("no renderer {other}"),
        }
    }

    // ------------------------------------------------------------- parent

    fn command(args: &[&str]) -> Option<String> {
        let out = Command::new(args[0]).args(&args[1..]).output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    fn load_average() -> String {
        command(&["sysctl", "-n", "vm.loadavg"]).unwrap_or_else(|| "unavailable".to_owned())
    }

    fn machine() -> String {
        let cpu = command(&["sysctl", "-n", "machdep.cpu.brand_string"]);
        let mem = command(&["sysctl", "-n", "hw.memsize"])
            .and_then(|m| m.parse::<u64>().ok())
            .map(|m| format!("{} GiB", m >> 30));
        let os = command(&["sw_vers", "-productVersion"]);
        let build = command(&["sw_vers", "-buildVersion"]);
        [
            cpu,
            mem,
            os.map(|o| format!("macOS {o} ({})", build.unwrap_or_default())),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
    }

    fn configs() -> Vec<String> {
        SCENES
            .iter()
            .flat_map(|s| RENDERERS.iter().map(move |r| format!("{s}/{r}")))
            .collect()
    }

    fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_string(&mut s);
            }
            s
        })
    }

    /// Runs one configuration's child; its standard output. Exits the
    /// program on a timeout or a failed child.
    fn run_child(config: &str, a: &Args) -> String {
        let mut command = Command::new(env::current_exe().expect("this program's path"));
        command
            .arg("child")
            .arg(a.runs.to_string())
            .arg(config)
            .arg(&a.qos)
            .arg(if a.samples { "1" } else { "0" });
        for (key, _) in env::vars_os() {
            if key.to_string_lossy().starts_with("MTL_") {
                command.env_remove(key);
            }
        }
        let start = Instant::now();
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the child starts");
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());
        let status = loop {
            if let Some(status) = child.try_wait().expect("the child's status") {
                break status;
            }
            if start.elapsed() >= CHILD_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!(
                    "TIMEOUT: {config} killed after {CHILD_TIMEOUT:?}; nothing written\n{}",
                    stderr.join().unwrap_or_default()
                );
                std::process::exit(3);
            }
            thread::sleep(Duration::from_millis(20));
        };
        let out = stdout.join().unwrap_or_default();
        let err = stderr.join().unwrap_or_default();
        eprint!("{err}");
        if !status.success() {
            eprintln!("FAILED: {config} ({status}); the run stops and nothing is written");
            std::process::exit(4);
        }
        eprintln!("{config}: {:.1} s", start.elapsed().as_secs_f64());
        out
    }

    struct Args {
        out: PathBuf,
        runs: usize,
        only: Vec<String>,
        pause: u64,
        gap: u64,
        qos: String,
        samples: bool,
    }

    fn args(raw: &[String]) -> Args {
        let usage = "usage: reference-timing OUT_DIR [--runs N] [--only NAME[,NAME...]] \
                     [--pause S] [--gap S] [--qos interactive|default] [--samples]";
        let mut out = None;
        let mut a = Args {
            out: PathBuf::new(),
            runs: DEFAULT_RUNS,
            only: Vec::new(),
            pause: DEFAULT_PAUSE,
            gap: DEFAULT_GAP,
            qos: "interactive".to_owned(),
            samples: false,
        };
        let mut it = raw.iter();
        while let Some(arg) = it.next() {
            let mut value = || it.next().expect(usage).clone();
            match arg.as_str() {
                "--runs" => a.runs = value().parse().expect(usage),
                "--only" => a.only.extend(value().split(',').map(str::to_owned)),
                "--pause" => a.pause = value().parse().expect(usage),
                "--gap" => a.gap = value().parse().expect(usage),
                "--qos" => a.qos = value(),
                "--samples" => a.samples = true,
                _ if out.is_none() && !arg.starts_with('-') => out = Some(PathBuf::from(arg)),
                _ => panic!("{usage}"),
            }
        }
        assert!(a.runs >= 1, "--runs must be at least 1");
        assert!(a.qos == "interactive" || a.qos == "default", "{usage}");
        a.out = out.expect(usage);
        a
    }

    fn parent(raw: &[String]) {
        let a = args(raw);
        let chosen: Vec<String> = configs()
            .into_iter()
            .filter(|c| a.only.is_empty() || a.only.iter().any(|o| c.contains(o.as_str())))
            .collect();
        assert!(!chosen.is_empty(), "--only matches no configuration");
        fs::create_dir_all(&a.out).expect("the output directory");
        let mut header = vec![
            "spinext-metal reference timing (spinext/crates/spinext-metal/examples/reference_timing.rs), \
             for spinext/reports/s4-metal-performance.md, \"Goals\""
                .to_owned(),
        ];
        if cfg!(debug_assertions) {
            header.push("WARNING: a debug build; the figures are not representative".to_owned());
        }
        let commit = command(&["git", "rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
        let dirty = command(&["git", "status", "--porcelain", "--untracked-files=no"])
            .map(|s| !s.is_empty());
        header.push(format!(
            "commit: {commit}{}",
            match dirty {
                Some(true) => " with uncommitted changes to tracked files",
                Some(false) => "",
                None => " (working tree state unknown)",
            }
        ));
        header.push(format!(
            "date: {}",
            command(&["date", "-u", "+%Y-%m-%dT%H:%M:%SZ"]).unwrap_or_else(|| "unknown".to_owned())
        ));
        header.push(format!("machine: {}", machine()));
        header.push(format!("command: reference-timing {}", raw.join(" ")));
        header.push(format!(
            "runs: each block (renderer, frame, cadence) runs in two halves, the configuration's blocks \
             in opposite orders, {} timed runs in each after a warm-up (b2b and throughput: back to back \
             until the median of the last {WARM_WINDOW} is within {}% of the {WARM_WINDOW} before, at \
             least {WARM_MIN} and {} s, at most {} s; 16.7ms: {PACED_WARMUP} paced); upper median (the 32nd of \
             62 at the default runs), minimum and maximum of both halves' {} runs; throughput rows: of estimates (T{BATCH} - T1) / {}",
            a.runs,
            WARM_TOLERANCE * 100.0,
            WARM_MIN_TIME.as_secs_f64(),
            WARM_MAX.as_secs(),
            2 * a.runs,
            BATCH - 1
        ));
        header.push(format!(
            "each configuration in a child process, MTL_* variables removed (validation off), wgpu \
             instance flags empty, {} s pause before the first and {} s before each",
            a.pause, a.gap
        ));
        header.push(format!(
            "metal at tile size T{}; reference checks: mean |difference| per channel at most \
             {MAX_MEAN_DIFFERENCE}, pixels with a channel more than 16 apart at most {MAX_FAR_PERCENT}%",
            TILE.pixels()
        ));
        header.push(format!(
            "measuring thread: --qos {} ({})",
            a.qos,
            if a.qos == "interactive" {
                "QOS_CLASS_USER_INTERACTIVE set with pthread_set_qos_class_self_np at the child's start"
            } else {
                "the class the child starts with, not changed"
            }
        ));
        header.push(format!(
            "configurations: {} of {}",
            chosen.len(),
            configs().len()
        ));
        header.push(format!(
            "load average at start (1, 5, 15 min): {}",
            load_average()
        ));
        eprintln!("{} configurations; pausing {} s", chosen.len(), a.pause);
        thread::sleep(Duration::from_secs(a.pause));
        let mut rows: Vec<String> = Vec::new();
        let mut samples: Vec<String> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        let start = Instant::now();
        for config in &chosen {
            thread::sleep(Duration::from_secs(a.gap));
            notes.push(format!("load average before {config}: {}", load_average()));
            let out = run_child(config, &a);
            for line in out.lines() {
                if let Some(r) = line.strip_prefix(ROW) {
                    rows.push(r.to_owned());
                } else if let Some(r) = line.strip_prefix(SAMPLE) {
                    samples.push(r.to_owned());
                } else if let Some(n) = line.strip_prefix(NOTE)
                    && !notes.iter().any(|x| x == n)
                {
                    notes.push(n.to_owned());
                }
            }
        }
        header.push(format!(
            "load average at end (1, 5, 15 min): {}",
            load_average()
        ));
        header.push(format!(
            "duration: {:.0} s after the first pause",
            start.elapsed().as_secs_f64()
        ));
        header.extend(notes);

        let mut s = String::new();
        writeln!(
            s,
            "# times of metal and its references; one row per (configuration, renderer, frame, cadence, measure)"
        )
        .unwrap();
        for h in &header {
            writeln!(s, "# {h}").unwrap();
        }
        for (c, meaning) in COLUMNS {
            writeln!(s, "# column {c}: {meaning}").unwrap();
        }
        let names: Vec<&str> = COLUMNS.iter().map(|(c, _)| *c).collect();
        writeln!(s, "{}", names.join("\t")).unwrap();
        for r in &rows {
            assert_eq!(
                r.split('\t').count(),
                names.len(),
                "a row with the wrong number of fields: {r}"
            );
            writeln!(s, "{r}").unwrap();
        }
        fs::write(a.out.join(FILE), s).expect("the file is written");
        eprintln!("written to {}", a.out.join(FILE).display());
        if a.samples {
            let mut t = String::new();
            writeln!(
                t,
                "# every timed run of {}, in run order: config, renderer, frame, cadence, measure, half \
                 (1 the first, 2 the second), values in microseconds separated by commas",
                a.out.join(FILE).display()
            )
            .unwrap();
            for r in &samples {
                writeln!(t, "{r}").unwrap();
            }
            fs::write(a.out.join(SAMPLES_FILE), t).expect("the samples file is written");
            eprintln!("written to {}", a.out.join(SAMPLES_FILE).display());
        }
    }

    pub fn main() {
        let raw: Vec<String> = env::args().skip(1).collect();
        if raw.first().map(String::as_str) == Some("child") {
            child(&raw[1..]);
        } else {
            parent(&raw);
        }
    }
}
