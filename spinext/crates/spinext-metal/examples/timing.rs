// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Timing of `metal` beside `cpu` and `simd`: the data for items 1 to 9
//! of S4's report (design/006, "What S4's report must show").
//!
//! ```text
//! cargo run --release -p spinext-metal --example metal-timing -- OUT_DIR \
//!     [--runs N] [--only NAME[,NAME...]] [--pause SECONDS] [--gap SECONDS]
//! ```
//!
//! Each configuration runs in a child process (this program again,
//! `metal-timing child RUNS NAME`) that is killed after [`CHILD_TIMEOUT`], with
//! every `MTL_*` variable removed from its environment, so Metal's API
//! and shader validation are off. The run pauses `--pause` seconds (90
//! by default) before the first child and `--gap` seconds (2 by default)
//! before each child, and records the load average at its start and end.
//! `--only` keeps the configurations whose names contain one of the
//! given strings. A child that fails, a check included, or times out
//! stops the run, and nothing is written.
//!
//! Configurations (the names `--only` matches):
//!
//! - `render/SCENE/DAMAGE/T{8,16}`: the multi-app scenes
//!   (`multiapp-{glyph,line,paragraph}` with and without `-rounded`
//!   windows, synthetic glyphs, 1280 × 800) with damage over the whole
//!   surface (`whole`) and over a 640 × 400 rectangle (`window`, as
//!   `spinext-simd`'s timing places it); and steps 1, 15 and 29 of the
//!   S2 recordings `typing`, `scroll` and `drag` at each granularity
//!   (`typing-line-step15`; Noto Sans when the corpus has it, as S2
//!   recorded them, else synthetic glyphs, which the header notes), each
//!   with its own damage (`step`).
//! - `rasterize/SCENE`: every fill of a multi-app scene.
//!
//! A render child rasterizes the scene's fills on `cpu`, `simd` (vector
//! kernels, 8 worker threads: its best setting in
//! `spinext/reports/s3-timing.md`), `metal` and the staged model, renders
//! the frame once on each onto a (0, 0, 0, 0) target, and asserts that
//! `simd`'s, `metal`'s and the model's bytes equal `cpu`'s before
//! anything is timed. It then times, interleaved run by run, each *row
//! kind* ([`Kind`]): `metal`, `render()`'s wall time and its command
//! buffers' GPU time; `metal_sampled`, a second Metal renderer whose
//! renders carry stage markers (`MetalRenderer::set_probe`), the GPU
//! time of each stage and of the command buffer; `metal_sampled_int16`
//! and `metal_sampled_float16`, as `metal_sampled` with the composite
//! kernel's timing-only level types (`testing::LevelType`, item 9); `cpu`
//! and `simd`, `render()`'s wall time. The two level types are not
//! checked against `cpu`: one extra render of each, before timing, is
//! compared with the exact mode's frame, and the pixels of D_T that
//! differ and the largest difference in a channel are written (item 9).
//! The same child writes the key
//! counts beside `cpu`'s counters (item 7), the keys beneath opaque
//! content counted by the model (item 8), and times the sort alone on
//! the model's unpacked keys (design/006's `KEY`, sorted from
//! `KEY_SORT_LO`), not the packed keys `metal` sorts, so the standalone
//! sort runs more passes than the frame's (item 4).
//!
//! A rasterize child checks every fill's raster value from `metal` (one
//! call per fill and `rasterize_all`) and `simd` against `cpu`'s, then
//! times rasterizing every fill per fill and batched (for `metal`, whose
//! `rasterize` queues, through the `flush` that rasterizes the queue on
//! the GPU and waits), and times the
//! piece sort alone on the pieces of the scene's largest fill and of
//! its median fill (item 4).
//!
//! Each time is the median of `--runs` timed runs (31 by default) after
//! [`WARMUP`] untimed ones; the minimum and maximum are kept.

#[cfg(target_os = "macos")]
fn main() {
    imp::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("timing: needs macOS and a Metal device");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod imp {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::io::Read;
    use std::path::{Path as FsPath, PathBuf};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};
    use std::{env, fs};

    use objc2_metal::{MTLBuffer, MTLCommandBuffer, MTLCommandQueue, MTLDevice};
    use spinext_core::layout::{KEY_SORT_LO, PIECE_SORT_LO};
    use spinext_core::{
        Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::{
        Buffer, CommandBuffer, MTLCreateSystemDefaultDevice, commit_and_wait, read_shared,
        shared_buffer,
    };
    use spinext_metal::model::ModelRenderer;
    use spinext_metal::model::rasterize::{emit_pieces, segments_of};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, LevelType, MARKS, RenderTimes};
    use spinext_simd::{Kernels, SimdRenderer};
    use spinext_sort::metal::{
        Count, IndirectCount, LookBackOptions, MetalSorter, Path, ResultBuffer, WriteOut,
    };
    use spinext_sort::sort_reference;
    use spinext_testkit::multiapp::{
        Config, Granularity, Interaction, MultiApp, TextSource, WINDOW_RADIUS, WindowKind,
        noto_sans,
    };
    use spinext_testkit::scene::{FillId, SceneDesc};

    /// Untimed runs before the timed ones.
    const WARMUP: usize = 3;
    /// Timed runs per measurement by default.
    const DEFAULT_RUNS: usize = 31;
    /// A child still running after this is killed and the run stops.
    const CHILD_TIMEOUT: Duration = Duration::from_secs(900);
    /// Seconds of rest before the first child, by default.
    const DEFAULT_PAUSE: u64 = 90;
    /// Seconds of rest before each child, by default.
    const DEFAULT_GAP: u64 = 2;
    /// `simd`'s worker threads.
    const SIMD_THREADS: usize = 8;
    /// The tile sizes timed.
    const TILES: [TileSize; 2] = [TileSize::T8, TileSize::T16];
    /// The recorded steps timed.
    const STEPS: [usize; 3] = [1, 15, 29];
    /// The recordings: 30 frames, frame 0 the start.
    const RECORDINGS: [&str; 3] = ["typing", "scroll", "drag"];
    /// Frames per recording.
    const FRAMES: usize = 30;
    /// The prefix of a child's data lines: `ROW`, the file, the fields.
    const ROW: &str = "ROW\t";
    /// The prefix of a child's notes for the header.
    const NOTE: &str = "NOTE\t";

    // ---------------------------------------------------------- the files

    /// A data file: its name, what a row is, and its columns with their
    /// meanings.
    struct FileSpec {
        name: &'static str,
        about: &'static str,
        columns: &'static [(&'static str, &'static str)],
    }

    const ITEM1: FileSpec = FileSpec {
        name: "item1-render.tsv",
        about: "item 1: render times; one row per (configuration, kind, measure)",
        columns: &[
            ("config", "the configuration's name"),
            ("scene", "multi-app scene or recording step"),
            ("tile", "tile size T"),
            (
                "damage",
                "whole, window (640 x 400) or step (the recorded step's damage)",
            ),
            (
                "damage_rects",
                "the damage rectangles, WxH@X,Y each, ';'-separated",
            ),
            ("instances", "instances in the frame"),
            (
                "kind",
                "metal: MetalRenderer, probe recording command-buffer times only; \
                 metal_sampled: a second MetalRenderer whose render passes carry stage markers; \
                 metal_sampled_int16, metal_sampled_float16: as metal_sampled, with the composite kernel's \
                 timing-only level type (16-bit integer, float16; item 9; not checked against cpu); \
                 cpu: CpuRenderer; simd: SimdRenderer, vector kernels, 8 worker threads",
            ),
            (
                "measure",
                "wall: render()'s wall time (validation, tables, encoding, GPU, copy-back); \
                 gpu_cb: GPUEndTime - GPUStartTime summed over the render's command buffers; \
                 place, sort, segment, composite: GPU time between the stage markers, \
                 1 tick = 1 ns (check tick_ratio); span: first marker's start to last marker's end; \
                 tick_ratio: span in ticks over gpu_cb in ns (1.0 when ticks are ns; value columns hold the ratio); \
                 passes: render passes per render, from MetalRenderer::pass_log (value columns hold the count)",
            ),
            ("runs", "timed runs"),
            ("median_us", "median over the runs, microseconds"),
            ("min_us", "minimum"),
            ("max_us", "maximum"),
        ],
    };

    const ITEM4: FileSpec = FileSpec {
        name: "item4-sort.tsv",
        about: "item 4: the sort alone, in its own command buffer, count read on the GPU (sort_indirect), GPU time of the command buffer; keys rows sort the model's unpacked keys (design/006's KEY, sorted from KEY_SORT_LO), not the packed keys metal sorts, so they run more passes than the frame's sort",
        columns: &[
            (
                "config",
                "the configuration whose keys or pieces are sorted",
            ),
            (
                "input",
                "keys: the keys place wrote for the frame (model, unsorted); pieces_largest, pieces_median: rasterize's pieces of the scene's fill with the most pieces, and of its median fill",
            ),
            ("count", "keys sorted"),
            ("lo", "lowest bit sorted on"),
            (
                "path",
                "chosen: ranking scatter, threadgroup count, direct write; lookback: look-back, default options",
            ),
            ("block", "keys per block"),
            ("runs", "timed runs"),
            (
                "median_us",
                "median GPU time of the command buffer, microseconds",
            ),
            ("min_us", "minimum"),
            ("max_us", "maximum"),
        ],
    };

    const ITEM6: FileSpec = FileSpec {
        name: "item6-rasterize.tsv",
        about: "item 6: rasterizing every fill of a scene on a renderer holding no rasters (each run's rasters released after it, untimed); wall time",
        columns: &[
            ("config", "the configuration's name"),
            ("fills", "fills rasterized"),
            ("segments", "prepared segments, all fills"),
            ("pieces", "pieces, all fills"),
            (
                "kind",
                "metal (rasterize() queues; the time includes the flush() that rasterizes the queue on the GPU and waits), \
                 simd (vector kernels, 8 worker threads) or cpu",
            ),
            (
                "mode",
                "per_fill: one rasterize() per fill; batched: one rasterize_all()",
            ),
            ("runs", "timed runs"),
            ("median_us", "median wall time, microseconds"),
            ("min_us", "minimum"),
            ("max_us", "maximum"),
        ],
    };

    const ITEM7: FileSpec = FileSpec {
        name: "item7-keys.tsv",
        about: "item 7: keys placed for the timed frame, beside cpu's counters (spinext/COUNTERS.md) for the same frame",
        columns: &[
            ("config", "the configuration's name"),
            ("scene", "multi-app scene or recording step"),
            ("tile", "tile size T"),
            ("damage", "damage label"),
            ("metal_keys", "keys metal placed (COUNT_TOTAL of its pass)"),
            ("model_keys", "keys the staged model placed"),
            ("cpu_keys_damage", "cpu's keys_damage"),
            ("cpu_clip_keys_damage", "cpu's clip_keys_damage"),
            (
                "equal",
                "yes when metal_keys = model_keys = cpu_keys_damage + cpu_clip_keys_damage",
            ),
            ("clip_share", "cpu_clip_keys_damage over metal_keys"),
            ("cpu_keys_skipped", "cpu's keys_skipped"),
            ("cpu_edge_keys", "cpu's edge_keys"),
            ("cpu_span_keys", "cpu's span_keys"),
            ("cpu_clip_edge_keys", "cpu's clip_edge_keys"),
            ("cpu_clip_span_keys", "cpu's clip_span_keys"),
            ("cpu_tiles", "cpu's tiles (of D_T)"),
            ("cpu_tiles_touched", "cpu's tiles_touched"),
            ("cpu_max_keys_per_tile", "cpu's max_keys_per_tile"),
            ("cpu_keys_all", "cpu's keys_all"),
        ],
    };

    const ITEM8: FileSpec = FileSpec {
        name: "item8-opaque.tsv",
        about: "item 8: keys of D_T beneath an opaque root key (model testing::keys_beneath_opaque), as a share of keys, counted by the model with the opaque skip off; metal skips the keys under a solid mark",
        columns: &[
            ("config", "the configuration's name"),
            ("scene", "multi-app scene or recording step"),
            ("tile", "tile size T"),
            ("damage", "damage label"),
            ("keys", "keys the model placed"),
            (
                "beneath_opaque",
                "keys before the last opaque root key of their tile",
            ),
            ("share", "beneath_opaque over keys"),
        ],
    };

    const ITEM9: FileSpec = FileSpec {
        name: "item9-levels.tsv",
        about: "item 9: the composite kernel's timing-only level types against the exact mode, from one untimed render of each on the configuration's frame; their composite times are item1-render.tsv's metal_sampled_int16 and metal_sampled_float16 rows",
        columns: &[
            ("config", "the configuration's name"),
            ("scene", "multi-app scene or recording step"),
            ("tile", "tile size T"),
            ("damage", "damage label"),
            ("level", "int16 or float16"),
            (
                "dt_pixels",
                "pixels of D_T (the damaged tiles, within the surface)",
            ),
            (
                "pixels_differing",
                "pixels of D_T whose RGBA8 value differs from the exact mode's",
            ),
            (
                "max_channel_diff",
                "the largest absolute difference in one channel, 8-bit levels",
            ),
        ],
    };

    const SHARES: FileSpec = FileSpec {
        name: "items2-3-shares.tsv",
        about: "items 2 and 3, derived from item1-render.tsv: each stage's median GPU time as a share of the sampled command buffer's median (metal_sampled)",
        columns: &[
            ("config", "the configuration's name"),
            ("tile", "tile size T"),
            ("damage", "damage label"),
            ("gpu_cb_sampled_us", "metal_sampled gpu_cb median"),
            ("place_share", "place over gpu_cb_sampled"),
            ("sort_share", "sort over gpu_cb_sampled"),
            ("segment_share", "segment over gpu_cb_sampled"),
            ("composite_share", "composite over gpu_cb_sampled"),
            ("largest_stage", "the stage with the largest share"),
            (
                "place_plus_sort_share",
                "(place + sort) over gpu_cb_sampled",
            ),
            ("metal_gpu_cb_us", "metal (unsampled) gpu_cb median"),
            ("metal_wall_us", "metal wall median"),
            (
                "place_plus_sort_over_wall",
                "(place + sort) over metal wall",
            ),
        ],
    };

    const CLIPS: FileSpec = FileSpec {
        name: "item5-clips.tsv",
        about: "item 5, derived from item1-render.tsv and item7-keys.tsv: clip keys' share, and place and sort GPU time with plain and rounded windows",
        columns: &[
            ("scene", "multi-app scene, plain and rounded"),
            ("tile", "tile size T"),
            ("damage", "damage label"),
            ("keys_plain", "metal keys, plain windows"),
            ("keys_rounded", "metal keys, rounded windows"),
            ("clip_keys_rounded", "cpu clip_keys_damage, rounded windows"),
            ("clip_share", "clip_keys_rounded over keys_rounded"),
            ("place_sort_plain_us", "place + sort medians, plain"),
            ("place_sort_rounded_us", "place + sort medians, rounded"),
            ("place_sort_ratio", "rounded over plain"),
        ],
    };

    // --------------------------------------------------------- measuring

    /// The median, minimum and maximum of a measurement's timed runs.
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

    fn fmt_stats(s: Stats) -> String {
        format!("{:.3}\t{:.3}\t{:.3}", s.median, s.min, s.max)
    }

    /// A row kind of item 1: a name and one timed render returning its
    /// measures. A variant of the composite pipeline is timed on the same
    /// frames by adding a kind.
    struct Kind<'a> {
        name: &'static str,
        run: Box<dyn FnMut() -> Vec<(&'static str, f64)> + 'a>,
    }

    /// Runs every kind [`WARMUP`] times untimed, then `runs` times timed,
    /// interleaved run by run; the stats of each (kind, measure).
    fn interleave(kinds: &mut [Kind<'_>], runs: usize) -> Vec<(&'static str, &'static str, Stats)> {
        let mut samples: BTreeMap<(usize, &'static str), (usize, Vec<f64>)> = BTreeMap::new();
        let mut order = 0;
        for i in 0..WARMUP + runs {
            for (k, kind) in kinds.iter_mut().enumerate() {
                let values = objc2::rc::autoreleasepool(|_| (kind.run)());
                if i >= WARMUP {
                    for (measure, v) in values {
                        let entry = samples.entry((k, measure)).or_insert_with(|| {
                            order += 1;
                            (order, Vec::new())
                        });
                        entry.1.push(v);
                    }
                }
            }
        }
        let mut out: Vec<_> = samples
            .into_iter()
            .map(|((k, m), (o, v))| (k, o, kinds[k].name, m, stats(v)))
            .collect();
        out.sort_by_key(|&(k, o, ..)| (k, o));
        out.into_iter().map(|(_, _, n, m, s)| (n, m, s)).collect()
    }

    fn micros(d: Duration) -> f64 {
        d.as_secs_f64() * 1e6
    }

    // ------------------------------------------------------------ scenes

    fn granularity_name(g: Granularity) -> &'static str {
        match g {
            Granularity::Glyph => "glyph",
            Granularity::Line => "line",
            Granularity::Paragraph => "paragraph",
        }
    }

    fn granularity_named(name: &str) -> Granularity {
        Granularity::ALL
            .into_iter()
            .find(|&g| granularity_name(g) == name)
            .unwrap_or_else(|| panic!("no granularity {name}"))
    }

    /// The 640 × 400 damage of `spinext-simd`'s timing (its "window").
    fn window_damage(size: SurfaceSize) -> Rect {
        let (w, h) = (size.width as i32, size.height as i32);
        Rect::new(w / 3 + 1, h / 3 + 1, w / 3 + 1 + w / 2, h / 3 + 1 + h / 2)
    }

    /// A multi-app scene, `glyph` or `glyph-rounded` and so on.
    fn multiapp(name: &str) -> SceneDesc {
        let (g, rounded) = match name.strip_suffix("-rounded") {
            Some(g) => (g, true),
            None => (name, false),
        };
        let mut app = MultiApp::new(Config {
            granularity: granularity_named(g),
            ..Config::default()
        })
        .expect("synthetic glyphs need no font file");
        app.set_window_radius(rounded.then_some(WINDOW_RADIUS));
        app.scene().0
    }

    /// Step `step` of recording `rec` at granularity `g`, with Noto Sans
    /// when the corpus has it, and a note of the text source.
    fn recording_step(rec: &str, g: Granularity, step: usize) -> (SceneDesc, &'static str) {
        let (text, source) = match noto_sans() {
            Some(font) => (TextSource::Font(font), "Noto Sans"),
            None => (TextSource::Synthetic, "synthetic glyphs (no corpus)"),
        };
        let mut app = MultiApp::new(Config {
            text,
            granularity: g,
            ..Config::default()
        })
        .expect("the font loads");
        let doc = app
            .window_of(WindowKind::Document)
            .expect("a document window");
        let interaction = match rec {
            "typing" => Interaction::Type {
                window: doc,
                chars: 1,
            },
            "scroll" => Interaction::Scroll {
                window: doc,
                pixels: 5,
            },
            "drag" => Interaction::Drag {
                window: doc,
                dx: 3,
                dy: 2,
            },
            other => panic!("no recording {other}"),
        };
        let recording = app.interact(interaction, FRAMES);
        let scene = recording.sequence.steps[step - 1].scene.clone();
        (scene, source)
    }

    // ------------------------------------------------- the configurations

    fn configs() -> Vec<String> {
        let mut out = Vec::new();
        let mut scenes = Vec::new();
        for rounded in [false, true] {
            for g in Granularity::ALL {
                let r = if rounded { "-rounded" } else { "" };
                scenes.push(format!("multiapp-{}{r}", granularity_name(g)));
            }
        }
        for s in &scenes {
            for damage in ["whole", "window"] {
                for t in TILES {
                    out.push(format!("render/{s}/{damage}/T{}", t.pixels()));
                }
            }
        }
        for rec in RECORDINGS {
            for g in Granularity::ALL {
                for step in STEPS {
                    for t in TILES {
                        out.push(format!(
                            "render/{rec}-{}-step{step}/step/T{}",
                            granularity_name(g),
                            t.pixels()
                        ));
                    }
                }
            }
        }
        for s in &scenes {
            out.push(format!("rasterize/{s}"));
        }
        out
    }

    // ------------------------------------------------------------ helpers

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
        let gpu = MTLCreateSystemDefaultDevice().map(|d| d.name().to_string());
        [
            cpu,
            mem,
            gpu.map(|g| format!("GPU {g}")),
            os.map(|o| format!("macOS {o} ({})", build.unwrap_or_default())),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
    }

    fn rects(damage: &[Rect]) -> String {
        damage
            .iter()
            .map(|r| format!("{}x{}@{},{}", r.x1 - r.x0, r.y1 - r.y0, r.x0, r.y0))
            .collect::<Vec<_>>()
            .join(";")
    }

    fn prepared(desc: &SceneDesc) -> Vec<(FillId, PreparedFill)> {
        desc.fills
            .iter()
            .map(|(&id, fill)| (id, spinext_core::prepare(fill).expect("prepares")))
            .collect()
    }

    /// The scene's frame on `r`, its fills rasterized in one
    /// `rasterize_all`.
    fn frame_on(
        r: &mut impl Renderer,
        desc: &SceneDesc,
        fills: &[(FillId, PreparedFill)],
    ) -> Frame {
        let list: Vec<PreparedFill> = fills.iter().map(|(_, f)| f.clone()).collect();
        let ids = r.rasterize_all(&list).expect("rasterizes");
        let rasters: BTreeMap<FillId, RasterId> =
            fills.iter().map(|(id, _)| *id).zip(ids).collect();
        desc.to_frame(&rasters).expect("every fill rasterized")
    }

    fn render_once(r: &mut impl Renderer, frame: &Frame, tile: TileSize) -> Vec<u8> {
        let mut target = Target::new(frame.size);
        r.render(frame, tile, &mut target).expect("renders");
        target.into_bytes()
    }

    /// Panics unless `got` equals `cpu`'s bytes, naming the first
    /// differing byte.
    fn check_bytes(who: &str, config: &str, got: &[u8], cpu: &[u8]) {
        if got != cpu {
            let i = got.iter().zip(cpu).position(|(a, b)| a != b).unwrap_or(0);
            panic!(
                "CHECK FAILED: {who} differs from cpu on {config} at byte {i} (pixel {}): \
                 {} against {}; not timed",
                i / 4,
                got.get(i).copied().unwrap_or(0),
                cpu.get(i).copied().unwrap_or(0)
            );
        }
    }

    fn row(file: &FileSpec, fields: &str) {
        println!("{ROW}{}\t{fields}", file.name);
    }

    fn note(text: &str) {
        println!("{NOTE}{text}");
    }

    // ---------------------------------------------------- the sort alone

    /// The three sorters item 4 compares, by name and block.
    fn sort_paths() -> [(&'static str, usize, Path); 3] {
        let chosen = Path::Ranking {
            count: Count::Threadgroup,
            write: WriteOut::Direct,
        };
        [
            ("chosen", 1024, chosen),
            ("lookback", 2048, Path::LookBack(LookBackOptions::default())),
            ("chosen", 256, chosen),
        ]
    }

    fn bytes_of(keys: &[u64]) -> Vec<u8> {
        keys.iter().flat_map(|k| k.to_ne_bytes()).collect()
    }

    /// Times sorting `keys` on bits `lo` to 63 with each of
    /// [`sort_paths`], interleaved, after checking each result against
    /// `sort_reference`; writes item 4's rows.
    fn time_sorts(config: &str, input: &str, keys: &[u64], lo: u32, runs: usize) {
        if keys.is_empty() {
            note(&format!("{config}: no {input} to sort"));
            return;
        }
        let device = MTLCreateSystemDefaultDevice().expect("a Metal device");
        let queue = device.newCommandQueue().expect("a command queue");
        let n = keys.len();
        let source = bytes_of(keys);
        let a = shared_buffer(&device, &source);
        let b = shared_buffer(&device, &source);
        let count = shared_buffer(&device, &(n as u32).to_ne_bytes());
        let mut expected = keys.to_vec();
        sort_reference(&mut expected, lo);
        let load = |buffer: &Buffer| {
            // SAFETY: shared storage of `source.len()` bytes, and every
            // command buffer that used it has completed.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    source.as_ptr(),
                    buffer.contents().as_ptr().cast::<u8>(),
                    source.len(),
                );
            }
        };
        let sort_once = |sorter: &MetalSorter| -> (f64, Vec<u8>) {
            objc2::rc::autoreleasepool(|_| {
                load(&a);
                let cb: objc2::rc::Retained<CommandBuffer> =
                    queue.commandBuffer().expect("a command buffer");
                let result = sorter
                    .sort_indirect(
                        &cb,
                        &a,
                        &b,
                        IndirectCount {
                            buffer: &count,
                            offset: 0,
                            max_count: n,
                        },
                        lo,
                    )
                    .expect("the sort is accepted");
                commit_and_wait(&cb).expect("the sort completes");
                let out = match result {
                    ResultBuffer::A => &a,
                    ResultBuffer::B => &b,
                };
                // SAFETY: shared storage, and its command buffer has
                // completed.
                let bytes = unsafe { read_shared(out) };
                ((cb.GPUEndTime() - cb.GPUStartTime()) * 1e6, bytes)
            })
        };
        let sorters: Vec<_> = sort_paths()
            .into_iter()
            .map(|(name, block, path)| {
                let s = MetalSorter::new(&device, block, n.max(block), path)
                    .unwrap_or_else(|e| panic!("sorter {name} {block}: {e}"));
                let (_, bytes) = sort_once(&s);
                check_bytes(
                    &format!("sort {name} {block} of {input}"),
                    config,
                    &bytes[..8 * n],
                    &bytes_of(&expected),
                );
                (name, block, s)
            })
            .collect();
        let mut times = vec![Vec::new(); sorters.len()];
        for i in 0..WARMUP + runs {
            for (j, (_, _, s)) in sorters.iter().enumerate() {
                let (t, _) = sort_once(s);
                if i >= WARMUP {
                    times[j].push(t);
                }
            }
        }
        for ((name, block, _), t) in sorters.iter().zip(times) {
            row(
                &ITEM4,
                &format!(
                    "{config}\t{input}\t{n}\t{lo}\t{name}\t{block}\t{runs}\t{}",
                    fmt_stats(stats(t))
                ),
            );
        }
    }

    // ------------------------------------------------------ render child

    /// Stage times in microseconds from a sampled pass's markers, at 1
    /// tick per nanosecond, with the span; `None` if a sample failed.
    fn stage_times(marks: &[[Option<u64>; 2]; MARKS]) -> Option<([f64; 4], f64)> {
        let mut st = [0.0; 4];
        for (i, s) in st.iter_mut().enumerate() {
            let end = marks[i][1]?;
            let start = marks[i + 1][0]?;
            *s = start.saturating_sub(end) as f64 / 1e3;
        }
        let span = marks[MARKS - 1][1]?.saturating_sub(marks[0][0]?) as f64 / 1e3;
        Some((st, span))
    }

    fn sum_gpu_us(passes: &[RenderTimes]) -> f64 {
        passes.iter().map(|p| p.gpu_seconds).sum::<f64>() * 1e6
    }

    /// Render passes `r` ran since `before` was read from its pass log.
    fn passes_since(r: &MetalRenderer, before: u32) -> f64 {
        f64::from(r.pass_log().passes - before)
    }

    /// A kind named `name` timing renders of `frame` on `r`, whose probe
    /// samples stages: the command buffer's GPU time and each stage's.
    fn sampled_kind<'a>(
        name: &'static str,
        r: &'a mut MetalRenderer,
        frame: &'a Frame,
        tile: TileSize,
    ) -> Kind<'a> {
        let mut target = Target::new(frame.size);
        Kind {
            name,
            run: Box::new(move || {
                let before = r.pass_log().passes;
                r.render(frame, tile, &mut target).expect("renders");
                let passes = r.take_render_times();
                let cb = sum_gpu_us(&passes);
                let last = passes.last().expect("a pass");
                let (st, span) = last
                    .marks
                    .as_ref()
                    .and_then(stage_times)
                    .expect("every stage marker sampled");
                vec![
                    ("gpu_cb", cb),
                    ("place", st[0]),
                    ("sort", st[1]),
                    ("segment", st[2]),
                    ("composite", st[3]),
                    ("span", span),
                    ("tick_ratio", span / (last.gpu_seconds * 1e6)),
                    ("passes", passes_since(r, before)),
                ]
            }),
        }
    }

    /// The pixels of D_T, the tiles of size `tile` that meet a rectangle
    /// of `damage`, within a surface of `size`: one flag per pixel.
    fn dt_mask(damage: &[Rect], size: SurfaceSize, tile: TileSize) -> Vec<bool> {
        let (w, h) = (size.width as i32, size.height as i32);
        let t = tile.pixels() as i32;
        let mut mask = vec![false; (w * h) as usize];
        for r in damage {
            let (x0, y0) = (r.x0.max(0), r.y0.max(0));
            let (x1, y1) = (r.x1.min(w), r.y1.min(h));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let (tx0, ty0) = (x0 / t, y0 / t);
            let (tx1, ty1) = ((x1 - 1) / t + 1, (y1 - 1) / t + 1);
            for y in ty0 * t..(ty1 * t).min(h) {
                for x in tx0 * t..(tx1 * t).min(w) {
                    mask[(y * w + x) as usize] = true;
                }
            }
        }
        mask
    }

    /// The pixels of `mask` whose RGBA8 values differ between `a` and
    /// `b`, the largest absolute difference in one channel over them, and
    /// the first pixel with that difference.
    fn differences(a: &[u8], b: &[u8], mask: &[bool]) -> (u64, u8, usize) {
        let mut pixels = 0;
        let mut largest = 0;
        let mut worst = 0;
        for (i, ((pa, pb), &m)) in a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0.iter())
            .zip(mask)
            .enumerate()
        {
            if m && pa != pb {
                pixels += 1;
                for (x, y) in pa.iter().zip(pb) {
                    if x.abs_diff(*y) > largest {
                        largest = x.abs_diff(*y);
                        worst = i;
                    }
                }
            }
        }
        (pixels, largest, worst)
    }

    fn render_child(config: &str, runs: usize) {
        let parts: Vec<&str> = config.split('/').collect();
        let [_, scene, damage_label, tile] = parts[..] else {
            panic!("a render configuration: {config}");
        };
        let tile = TILES
            .into_iter()
            .find(|t| format!("T{}", t.pixels()) == tile)
            .expect("a tile size");
        let desc = if let Some(name) = scene.strip_prefix("multiapp-") {
            let mut desc = multiapp(name);
            let size = desc.frame.size;
            desc.frame.damage = vec![match damage_label {
                "whole" => Rect::of_surface(size),
                "window" => window_damage(size),
                other => panic!("no damage {other}"),
            }];
            desc
        } else {
            let (head, step) = scene.rsplit_once("-step").expect("a recording step");
            let (rec, g) = head.split_once('-').expect("recording-granularity");
            let (desc, source) =
                recording_step(rec, granularity_named(g), step.parse().expect("a step"));
            note(&format!("recordings: text from {source}"));
            desc
        };
        let fills = prepared(&desc);

        // The check: every renderer's bytes equal cpu's.
        let mut cpu = CpuRenderer::new();
        let cpu_frame = frame_on(&mut cpu, &desc, &fills);
        let damage = cpu_frame.damage.clone();
        let reference = render_once(&mut cpu, &cpu_frame, tile);
        let counts = cpu.frame_counts(&cpu_frame, &damage, tile).expect("counts");
        let mut simd = SimdRenderer::with_threads_and_kernels(SIMD_THREADS, Kernels::Vector);
        let simd_frame = frame_on(&mut simd, &desc, &fills);
        check_bytes(
            "simd",
            config,
            &render_once(&mut simd, &simd_frame, tile),
            &reference,
        );
        let mut model = ModelRenderer::new();
        let model_frame = frame_on(&mut model, &desc, &fills);
        check_bytes(
            "model",
            config,
            &render_once(&mut model, &model_frame, tile),
            &reference,
        );
        let mut metal = MetalRenderer::new().expect("a Metal device");
        metal.set_probe(false).expect("a probe");
        let metal_frame = frame_on(&mut metal, &desc, &fills);
        check_bytes(
            "metal",
            config,
            &render_once(&mut metal, &metal_frame, tile),
            &reference,
        );
        let metal_keys = metal.take_render_times().last().map_or(0, |p| p.keys);
        let mut sampled = MetalRenderer::new().expect("a Metal device");
        if let Err(e) = sampled.set_probe(true) {
            panic!("stage-boundary sampling is not available on this device: {e}");
        }
        let sampled_frame = frame_on(&mut sampled, &desc, &fills);
        check_bytes(
            "metal (sampled)",
            config,
            &render_once(&mut sampled, &sampled_frame, tile),
            &reference,
        );
        sampled.take_render_times();

        // Item 9: the timing-only level types, each on a renderer of its
        // own with the same probe as `sampled`, compared with the exact
        // mode's frame (which equals cpu's) over D_T; not checked.
        let mask = dt_mask(&damage, desc.frame.size, tile);
        let dt_pixels = mask.iter().filter(|&&m| m).count();
        let mut variants = Vec::new();
        for (level, name, kind) in [
            (LevelType::Int16, "int16", "metal_sampled_int16"),
            (LevelType::Float16, "float16", "metal_sampled_float16"),
        ] {
            let mut r = MetalRenderer::new().expect("a Metal device");
            r.set_level_type(level);
            if let Err(e) = r.set_probe(true) {
                panic!("stage-boundary sampling is not available on this device: {e}");
            }
            let frame = frame_on(&mut r, &desc, &fills);
            let bytes = render_once(&mut r, &frame, tile);
            r.take_render_times();
            let (pixels, largest, worst) = differences(&bytes, &reference, &mask);
            let outside = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .zip(reference.as_chunks::<4>().0)
                .zip(&mask)
                .filter(|((a, b), m)| !**m && a != b)
                .count();
            assert_eq!(outside, 0, "{name} on {config}: pixels outside D_T differ");
            row(
                &ITEM9,
                &format!(
                    "{config}\t{scene}\t{}\t{damage_label}\t{name}\t{dt_pixels}\t{pixels}\t{largest}",
                    tile.pixels()
                ),
            );
            eprintln!(
                "{config}: {name}: {pixels} of {dt_pixels} pixels of D_T differ, by at most {largest}; \
                 first at pixel ({}, {}): {:?} against the exact mode's {:?}",
                worst % desc.frame.size.width as usize,
                worst / desc.frame.size.width as usize,
                &bytes[4 * worst..4 * worst + 4],
                &reference[4 * worst..4 * worst + 4],
            );
            variants.push((kind, r, frame));
        }
        eprintln!("{config}: checked; timing");

        // Items 7 and 8, from the frame just checked.
        let size = desc.frame.size;
        let model_keys = model.keys().len() as u64;
        let beneath = model.keys_beneath_opaque(tile, size);
        let t = tile.pixels();
        let key = format!(
            "{config}\t{scene}\t{t}\t{damage_label}\t{}\t{}",
            rects(&damage),
            desc.frame.instances.len()
        );
        let short = format!("{config}\t{scene}\t{t}\t{damage_label}");
        let cpu_placed = counts.keys_damage + counts.clip_keys_damage;
        let equal = u64::from(metal_keys) == model_keys && model_keys == cpu_placed;
        let share = |a: u64, b: u64| if b == 0 { 0.0 } else { a as f64 / b as f64 };
        row(
            &ITEM7,
            &format!(
                "{short}\t{metal_keys}\t{model_keys}\t{}\t{}\t{}\t{:.5}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                counts.keys_damage,
                counts.clip_keys_damage,
                if equal { "yes" } else { "no" },
                share(counts.clip_keys_damage, u64::from(metal_keys)),
                counts.keys_skipped,
                counts.edge_keys,
                counts.span_keys,
                counts.clip_edge_keys,
                counts.clip_span_keys,
                counts.tiles,
                counts.tiles_touched,
                counts.max_keys_per_tile,
                counts.keys_all,
            ),
        );
        row(
            &ITEM8,
            &format!(
                "{short}\t{model_keys}\t{beneath}\t{:.5}",
                share(beneath, model_keys)
            ),
        );

        // Item 1: the kinds, interleaved.
        let mut kinds = Vec::new();
        {
            let mut target = Target::new(size);
            let (r, f) = (&mut metal, &metal_frame);
            kinds.push(Kind {
                name: "metal",
                run: Box::new(move || {
                    let before = r.pass_log().passes;
                    let start = Instant::now();
                    r.render(f, tile, &mut target).expect("renders");
                    let wall = micros(start.elapsed());
                    let passes = r.take_render_times();
                    vec![
                        ("wall", wall),
                        ("gpu_cb", sum_gpu_us(&passes)),
                        ("passes", passes_since(r, before)),
                    ]
                }),
            });
        }
        kinds.push(sampled_kind(
            "metal_sampled",
            &mut sampled,
            &sampled_frame,
            tile,
        ));
        for (kind, r, frame) in &mut variants {
            kinds.push(sampled_kind(kind, r, frame, tile));
        }
        {
            let mut target = Target::new(size);
            let (r, f) = (&mut cpu, &cpu_frame);
            kinds.push(Kind {
                name: "cpu",
                run: Box::new(move || {
                    let start = Instant::now();
                    r.render(f, tile, &mut target).expect("renders");
                    vec![("wall", micros(start.elapsed()))]
                }),
            });
        }
        {
            let mut target = Target::new(size);
            let (r, f) = (&mut simd, &simd_frame);
            kinds.push(Kind {
                name: "simd",
                run: Box::new(move || {
                    let start = Instant::now();
                    r.render(f, tile, &mut target).expect("renders");
                    vec![("wall", micros(start.elapsed()))]
                }),
            });
        }
        for (kind, measure, s) in interleave(&mut kinds, runs) {
            row(
                &ITEM1,
                &format!("{key}\t{kind}\t{measure}\t{runs}\t{}", fmt_stats(s)),
            );
        }
        drop(kinds);

        // Item 4: the model's unpacked keys for this frame (design/006's
        // `KEY`, sorted from `KEY_SORT_LO`), not the packed keys `metal`
        // sorts, so this sort runs more passes than the frame's.
        let keys = model.keys().to_vec();
        time_sorts(config, "keys", &keys, KEY_SORT_LO, runs);
    }

    // --------------------------------------------------- rasterize child

    fn rasterize_child(config: &str, runs: usize) {
        let name = config
            .strip_prefix("rasterize/multiapp-")
            .expect("a rasterize configuration");
        let desc = multiapp(name);
        let fills = prepared(&desc);
        let list: Vec<PreparedFill> = fills.iter().map(|(_, f)| f.clone()).collect();
        let segments: usize = list.iter().map(|f| f.segments.len()).sum();
        let pieces: Vec<Vec<u64>> = list.iter().map(|f| emit_pieces(&segments_of(f))).collect();
        let total_pieces: usize = pieces.iter().map(Vec::len).sum();

        // The check: every raster value equals cpu's.
        let mut cpu = CpuRenderer::new();
        let ids: Vec<RasterId> = list
            .iter()
            .map(|f| cpu.rasterize(f).expect("rasterizes"))
            .collect();
        let values: Vec<_> = ids
            .iter()
            .map(|&id| cpu.raster_value(id).expect("held"))
            .collect();
        let check = |who: &str, r: &mut dyn Renderer, ids: Vec<RasterId>| {
            for (k, (&id, want)) in ids.iter().zip(&values).enumerate() {
                let got = r.raster_value(id).expect("held");
                assert!(
                    got == *want,
                    "CHECK FAILED: {who}'s raster value of fill {k} differs from cpu's on {config}; not timed"
                );
            }
            for id in ids {
                r.release(id).expect("held");
            }
        };
        let mut metal = MetalRenderer::new().expect("a Metal device");
        let per: Vec<RasterId> = list
            .iter()
            .map(|f| metal.rasterize(f).expect("rasterizes"))
            .collect();
        check("metal per fill", &mut metal, per);
        let all = metal.rasterize_all(&list).expect("rasterizes");
        check("metal batched", &mut metal, all);
        let mut simd = SimdRenderer::with_threads_and_kernels(SIMD_THREADS, Kernels::Vector);
        let per: Vec<RasterId> = list
            .iter()
            .map(|f| simd.rasterize(f).expect("rasterizes"))
            .collect();
        check("simd per fill", &mut simd, per);
        let all = simd.rasterize_all(&list).expect("rasterizes");
        check("simd batched", &mut simd, all);
        for id in ids {
            cpu.release(id).expect("held");
        }
        eprintln!("{config}: checked; timing");

        // `metal`'s rasterize queues; its flush rasterizes the queue on
        // the GPU and waits. The other renderers rasterize in the call.
        fn flush_metal(r: &mut MetalRenderer) {
            r.flush();
        }
        fn no_flush<R>(_: &mut R) {}
        fn per_fill<'a, R: Renderer>(
            r: &'a mut R,
            list: &'a [PreparedFill],
            settle: fn(&mut R),
        ) -> Box<dyn FnMut() -> Vec<(&'static str, f64)> + 'a> {
            Box::new(move || {
                let start = Instant::now();
                let ids: Vec<RasterId> = list
                    .iter()
                    .map(|f| r.rasterize(f).expect("rasterizes"))
                    .collect();
                settle(r);
                let t = micros(start.elapsed());
                for id in ids {
                    r.release(id).expect("held");
                }
                vec![("per_fill", t)]
            })
        }
        fn batched<'a, R: Renderer>(
            r: &'a mut R,
            list: &'a [PreparedFill],
            settle: fn(&mut R),
        ) -> Box<dyn FnMut() -> Vec<(&'static str, f64)> + 'a> {
            Box::new(move || {
                let start = Instant::now();
                let ids = r.rasterize_all(list).expect("rasterizes");
                settle(r);
                let t = micros(start.elapsed());
                for id in ids {
                    r.release(id).expect("held");
                }
                vec![("batched", t)]
            })
        }
        let mut metal2 = MetalRenderer::new().expect("a Metal device");
        let mut simd2 = SimdRenderer::with_threads_and_kernels(SIMD_THREADS, Kernels::Vector);
        let mut kinds = vec![
            Kind {
                name: "metal",
                run: per_fill(&mut metal, &list, flush_metal),
            },
            Kind {
                name: "metal",
                run: batched(&mut metal2, &list, flush_metal),
            },
            Kind {
                name: "simd",
                run: per_fill(&mut simd, &list, no_flush),
            },
            Kind {
                name: "simd",
                run: batched(&mut simd2, &list, no_flush),
            },
            Kind {
                name: "cpu",
                run: per_fill(&mut cpu, &list, no_flush),
            },
        ];
        for (kind, mode, s) in interleave(&mut kinds, runs) {
            row(
                &ITEM6,
                &format!(
                    "{config}\t{}\t{segments}\t{total_pieces}\t{kind}\t{mode}\t{runs}\t{}",
                    list.len(),
                    fmt_stats(s)
                ),
            );
        }
        drop(kinds);

        // Item 4: the piece sort on the largest and the median fill.
        let mut by_size: Vec<&Vec<u64>> = pieces.iter().collect();
        by_size.sort_by_key(|p| p.len());
        if let (Some(largest), Some(median)) = (by_size.last(), by_size.get(by_size.len() / 2)) {
            time_sorts(config, "pieces_largest", largest, PIECE_SORT_LO, runs);
            time_sorts(config, "pieces_median", median, PIECE_SORT_LO, runs);
        }
    }

    fn child(args: &[String]) {
        let runs: usize = args[0].parse().expect("runs");
        let config = &args[1];
        if config.starts_with("render/") {
            render_child(config, runs);
        } else {
            rasterize_child(config, runs);
        }
    }

    // ------------------------------------------------------------- parent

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
    fn run_child(config: &str, runs: usize) -> String {
        let mut command = Command::new(env::current_exe().expect("this program's path"));
        command.arg("child").arg(runs.to_string()).arg(config);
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
    }

    fn args(raw: &[String]) -> Args {
        let usage =
            "usage: metal-timing OUT_DIR [--runs N] [--only NAME[,NAME...]] [--pause S] [--gap S]";
        let mut out = None;
        let mut a = Args {
            out: PathBuf::new(),
            runs: DEFAULT_RUNS,
            only: Vec::new(),
            pause: DEFAULT_PAUSE,
            gap: DEFAULT_GAP,
        };
        let mut it = raw.iter();
        while let Some(arg) = it.next() {
            let mut value = || it.next().expect(usage).clone();
            match arg.as_str() {
                "--runs" => a.runs = value().parse().expect(usage),
                "--only" => a.only.extend(value().split(',').map(str::to_owned)),
                "--pause" => a.pause = value().parse().expect(usage),
                "--gap" => a.gap = value().parse().expect(usage),
                _ if out.is_none() && !arg.starts_with('-') => out = Some(PathBuf::from(arg)),
                _ => panic!("{usage}"),
            }
        }
        assert!(a.runs >= 1, "--runs must be at least 1");
        a.out = out.expect(usage);
        a
    }

    /// A row's fields.
    type Fields = Vec<String>;

    fn col(spec: &FileSpec, name: &str) -> usize {
        spec.columns
            .iter()
            .position(|(c, _)| *c == name)
            .unwrap_or_else(|| panic!("no column {name} in {}", spec.name))
    }

    /// Item 1's median for (config, kind, measure).
    fn median(item1: &[Fields], config: &str, kind: &str, measure: &str) -> Option<f64> {
        let (c, k, m, v) = (
            col(&ITEM1, "config"),
            col(&ITEM1, "kind"),
            col(&ITEM1, "measure"),
            col(&ITEM1, "median_us"),
        );
        item1
            .iter()
            .find(|r| r[c] == config && r[k] == kind && r[m] == measure)
            .and_then(|r| r[v].parse().ok())
    }

    fn shares(item1: &[Fields]) -> Vec<String> {
        let mut seen = Vec::new();
        let c = col(&ITEM1, "config");
        for r in item1 {
            if !seen.contains(&r[c]) {
                seen.push(r[c].clone());
            }
        }
        let mut out = Vec::new();
        for config in seen {
            let m = |kind: &str, measure: &str| median(item1, &config, kind, measure);
            let (Some(cb), Some(place), Some(sort), Some(segment), Some(composite)) = (
                m("metal_sampled", "gpu_cb"),
                m("metal_sampled", "place"),
                m("metal_sampled", "sort"),
                m("metal_sampled", "segment"),
                m("metal_sampled", "composite"),
            ) else {
                continue;
            };
            let r = item1.iter().find(|r| r[c] == config).expect("a row");
            let stages = [
                ("place", place),
                ("sort", sort),
                ("segment", segment),
                ("composite", composite),
            ];
            let largest = stages
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .expect("stages")
                .0;
            let wall = m("metal", "wall").unwrap_or(f64::NAN);
            out.push(format!(
                "{config}\t{}\t{}\t{cb:.3}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{largest}\t{:.4}\t{:.3}\t{wall:.3}\t{:.4}",
                r[col(&ITEM1, "tile")],
                r[col(&ITEM1, "damage")],
                place / cb,
                sort / cb,
                segment / cb,
                composite / cb,
                (place + sort) / cb,
                m("metal", "gpu_cb").unwrap_or(f64::NAN),
                (place + sort) / wall,
            ));
        }
        out
    }

    fn clips(item1: &[Fields], item7: &[Fields]) -> Vec<String> {
        let mut out = Vec::new();
        let (c7, mk, ck) = (
            col(&ITEM7, "config"),
            col(&ITEM7, "metal_keys"),
            col(&ITEM7, "cpu_clip_keys_damage"),
        );
        let keys = |config: &str, column: usize| -> Option<f64> {
            item7
                .iter()
                .find(|r| r[c7] == config)
                .and_then(|r| r[column].parse().ok())
        };
        for g in Granularity::ALL {
            for damage in ["whole", "window"] {
                for t in TILES {
                    let g = granularity_name(g);
                    let t = t.pixels();
                    let plain = format!("render/multiapp-{g}/{damage}/T{t}");
                    let rounded = format!("render/multiapp-{g}-rounded/{damage}/T{t}");
                    let ps = |config: &str| {
                        Some(
                            median(item1, config, "metal_sampled", "place")?
                                + median(item1, config, "metal_sampled", "sort")?,
                        )
                    };
                    let (Some(kp), Some(kr), Some(clip), Some(pp), Some(pr)) = (
                        keys(&plain, mk),
                        keys(&rounded, mk),
                        keys(&rounded, ck),
                        ps(&plain),
                        ps(&rounded),
                    ) else {
                        continue;
                    };
                    out.push(format!(
                        "multiapp-{g}\t{t}\t{damage}\t{kp}\t{kr}\t{clip}\t{:.5}\t{pp:.3}\t{pr:.3}\t{:.4}",
                        clip / kr,
                        pr / pp
                    ));
                }
            }
        }
        out
    }

    fn write_file(dir: &FsPath, header: &[String], spec: &FileSpec, rows: &[String]) {
        let mut s = String::new();
        writeln!(s, "# {}", spec.about).unwrap();
        for h in header {
            writeln!(s, "# {h}").unwrap();
        }
        for (c, meaning) in spec.columns {
            writeln!(s, "# column {c}: {meaning}").unwrap();
        }
        let names: Vec<&str> = spec.columns.iter().map(|(c, _)| *c).collect();
        writeln!(s, "{}", names.join("\t")).unwrap();
        for r in rows {
            assert_eq!(
                r.split('\t').count(),
                names.len(),
                "a row of {} with the wrong number of fields: {r}",
                spec.name
            );
            writeln!(s, "{r}").unwrap();
        }
        fs::write(dir.join(spec.name), s).expect("the file is written");
    }

    fn parent(raw: &[String]) {
        let a = args(raw);
        let all = configs();
        let chosen: Vec<String> = all
            .into_iter()
            .filter(|c| a.only.is_empty() || a.only.iter().any(|o| c.contains(o.as_str())))
            .collect();
        assert!(!chosen.is_empty(), "--only matches no configuration");
        fs::create_dir_all(&a.out).expect("the output directory");
        let mut header = vec![
            "spinext-metal timing (spinext/crates/spinext-metal/examples/timing.rs), design/006 items 1 to 9".to_owned(),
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
        header.push(format!("command: metal-timing {}", raw.join(" ")));
        header.push(format!(
            "runs: median, minimum and maximum of {} timed runs after {WARMUP} untimed, kinds interleaved run by run",
            a.runs
        ));
        header.push(format!(
            "each configuration in a child process, MTL_* variables removed (validation off), {} s pause before the first and {} s before each",
            a.pause, a.gap
        ));
        header.push(format!(
            "configurations: {} of {}",
            chosen.len(),
            configs().len()
        ));
        let load_start = load_average();
        eprintln!("{} configurations; pausing {} s", chosen.len(), a.pause);
        thread::sleep(Duration::from_secs(a.pause));
        let mut rows: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut notes: Vec<String> = Vec::new();
        let start = Instant::now();
        for config in &chosen {
            thread::sleep(Duration::from_secs(a.gap));
            let out = run_child(config, a.runs);
            for line in out.lines() {
                if let Some(r) = line.strip_prefix(ROW) {
                    let (file, fields) = r.split_once('\t').expect("a row");
                    rows.entry(file.to_owned())
                        .or_default()
                        .push(fields.to_owned());
                } else if let Some(n) = line.strip_prefix(NOTE)
                    && !notes.iter().any(|x| x == n)
                {
                    notes.push(n.to_owned());
                }
            }
        }
        header.push(format!(
            "load average at start (1, 5, 15 min): {load_start}"
        ));
        header.push(format!(
            "load average at end (1, 5, 15 min): {}",
            load_average()
        ));
        header.push(format!(
            "duration: {:.0} s after the first pause",
            start.elapsed().as_secs_f64()
        ));
        header.extend(notes);
        let fields = |spec: &FileSpec| -> Vec<Fields> {
            rows.get(spec.name)
                .map(|v| {
                    v.iter()
                        .map(|r| r.split('\t').map(str::to_owned).collect())
                        .collect()
                })
                .unwrap_or_default()
        };
        let item1 = fields(&ITEM1);
        let item7 = fields(&ITEM7);
        let derived = [(SHARES, shares(&item1)), (CLIPS, clips(&item1, &item7))];
        for spec in [ITEM1, ITEM4, ITEM6, ITEM7, ITEM8, ITEM9] {
            write_file(
                &a.out,
                &header,
                &spec,
                rows.get(spec.name).map_or(&[][..], |v| v),
            );
        }
        for (spec, r) in derived {
            write_file(&a.out, &header, &spec, &r);
        }
        eprintln!("written to {}", a.out.display());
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
