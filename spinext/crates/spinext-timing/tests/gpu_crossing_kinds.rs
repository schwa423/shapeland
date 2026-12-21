// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crossing blocks per frame kind on `metal` (design/018, section 5,
//! step h0), macOS only and only with `SPINEXT_REQUIRE_METAL=1`
//! (otherwise a skip line and a pass; with it a Metal device is
//! required). Harness runs are children of the harness's binary, killed
//! after a timeout, into temporary directories under the system's, one at
//! a time.
//!
//! - `gpu_setup_leaves_no_render_time`: on `crossing_kinds.rs`'s snippet
//!   scene and views (300 × 200), for every kind, `crossing_setup` on a
//!   `metal` stage leaves `take_render_times` empty; the rehearsal's
//!   counts equal `cpu`'s and are equal across two fresh stages;
//!   `bound_overflows` 0 after a `flush`.
//! - `gpu_crossing_blocks_run`: two runs of `bench-second:tiger-1280x800`
//!   (Tiger's file present, else skipped) with one sample a block: the
//!   blocks in `second_kinds_of`'s order; each new block's rows exactly
//!   the `crossing` block's (`frame_wall`, `frame_cpu`, `prepare_wall`,
//!   `gpu_cb_plain` and the probes'); its check before timing passed
//!   (`pixels` and `bound_overflows` 0, the run exiting 0); its items the
//!   `crossing` block's names plus the eight `_T` items; the `_T` items
//!   equal across the two runs; the level pair 8 → 32 for the `-in`
//!   kinds and 32 → 8 for the `-out` kinds. For the cold kinds (levels
//!   kept 1): the `_A`, `_B`, `_A2` items equal to the `crossing`
//!   block's; the `_T` items equal to `crossing_rehearsal` of the same
//!   kind on `cpu` over the scene loaded as the bench loads it, and
//!   `paths_uploaded_T` the timed view's fills in view (161 for B, 182
//!   for A, the `crossing` block's `fills_in_view`). For the back kinds
//!   (levels kept 2 from h1, design/018 section 5, check included): `_A`
//!   equal to the `crossing` block's; `_B` its cold crossing keeping A's
//!   level and `_A2` a reversal ([`back_check_items`]); the `_T` items
//!   equal to `crossing_rehearsal` on a `cpu` stage at levels kept 2,
//!   `paths_uploaded_T` 0.
//!
//! Not reachable from here and left to a builder's unit test in
//! `bench_second.rs`: that `SetupFrames::frame` uses `crossing_timed`'s
//! view (the rows above do not name the view), and that `setup` runs
//! before every warm-up frame.
//!
//! `gpu_crossing_blocks_run` asserts the back kinds at levels kept 2 and
//! is ignored until h1 (`#[ignore = "h1"]`).

#![cfg(target_os = "macos")]

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use spinext_core::{SurfaceSize, TileSize};
use spinext_metal::renderer::testing::Hooks;
use spinext_timing::demo::frame::{
    DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage, load_scene,
};
use spinext_timing::demo::scenes::{Home, TIGER, stroke_level};
use spinext_timing::demo::view::{RendererKind, View};
use spinext_timing::tsv::{RunsFile, SamplesFile, SummaryFile};
use spinext_timing::workloads::bench::{
    BENCH_SCENES_VAR, SecondKind, bench_file, bench_second_block, crossing_views, read_bench,
    second_kinds_of,
};
use spinext_timing::workloads::crossing::{crossing_rehearsal, crossing_setup};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");
/// A run's timeout: state reads, nine blocks' checks and warm-ups.
const RUN_TIMEOUT: Duration = Duration::from_secs(150);

/// Held while a case uses the GPU, so that cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

const CROSSINGS: [SecondKind; 4] = [
    SecondKind::CrossingIn,
    SecondKind::CrossingOut,
    SecondKind::CrossingBackIn,
    SecondKind::CrossingBackOut,
];

/// The `SecondBuilt` items' names, as `second_items` gives them.
const COUNTS: [&str; 8] = [
    "level",
    "fills_placed",
    "segments_placed",
    "fills_refused",
    "paths_uploaded",
    "flats_released",
    "flats_held",
    "flat_bytes_held",
];

fn gate(case: &str) -> bool {
    if env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {case}: set {REQUIRE_VAR}=1 to run it");
        return false;
    }
    true
}

/// `demo_frames2.rs`'s snippet scene, as `crossing_kinds.rs`.
const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 110">
  <rect x="9" y="11" width="47" height="31" fill="#b02818"/>
  <path d="M 64 14 C 108 0 118 52 72 58 Z" fill="#1848b8" stroke="#0c0c0c" stroke-width="3" stroke-linejoin="round"/>
  <g opacity="0.55">
    <ellipse cx="40" cy="74" rx="24" ry="15" fill="#18a038" fill-opacity="0.7"/>
    <path d="M 12 96 L 70 80 L 118 98" fill="none" stroke="#7a3c00" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>
  </g>
  <path d="M 84 70 L 104 62 L 112 84 L 96 76" fill="none" stroke="#5a0090" stroke-width="2.25" stroke-linejoin="miter"/>
  <path d="M 124 12 h 26 v 60 h -26 Z M 130 24 h 14 v 36 h -14 Z" fill="#d89800" fill-rule="evenodd"/>
  <path d="M 120 100 Q 140 70 156 104 Z" fill="#006070"/>
</svg>"##;

const SNIPPET_DIMS: (u32, u32) = (300, 200);

fn second(kind: RendererKind) -> Stage {
    Stage::with_preparation(kind, Preparation::Second).expect("a stage")
}

fn rehearse(
    kind: RendererKind,
    scene: &DemoScene,
    k: SecondKind,
    views: &[View; 2],
    size: SurfaceSize,
) -> SecondBuilt {
    let mut stage = second(kind);
    crossing_rehearsal(&mut stage, scene, k, views, size, TileSize::T16)
        .unwrap_or_else(|e| panic!("{} on {kind:?}: {e}", k.name()))
}

/// For every kind on the snippet: no render time left after
/// `crossing_setup` on `metal`; the rehearsal's counts equal `cpu`'s and
/// equal across two fresh `metal` stages; `bound_overflows` 0.
#[test]
fn gpu_setup_leaves_no_render_time() {
    if !gate("gpu_setup_leaves_no_render_time") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let scene = load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap();
    let home = View::home(scene.home, SNIPPET_DIMS).unwrap();
    let views = crossing_views(home, SNIPPET_DIMS).unwrap();
    let size = SurfaceSize::new(SNIPPET_DIMS.0, SNIPPET_DIMS.1);
    for k in CROSSINGS {
        let what = k.name();
        let mut metal = second(RendererKind::Metal);
        crossing_setup(&mut metal, &scene, k, &views, size, TileSize::T16)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        let DemoRenderer::Metal(m) = metal.renderer() else {
            panic!("a metal stage");
        };
        let left = m.take_render_times();
        assert!(
            left.is_empty(),
            "{what}: {} render times left after crossing_setup",
            left.len()
        );
        let cpu = rehearse(RendererKind::Cpu, &scene, k, &views, size);
        let one = rehearse(RendererKind::Metal, &scene, k, &views, size);
        let two = rehearse(RendererKind::Metal, &scene, k, &views, size);
        assert_eq!(one, cpu, "{what}: metal against cpu");
        assert_eq!(two, one, "{what}: two metal stages");
        let DemoRenderer::Metal(m) = metal.renderer() else {
            panic!("a metal stage");
        };
        m.flush();
        assert_eq!(m.bound_overflows(), 0, "{what}: bound_overflows");
    }
}

/// A temporary directory under the system's, removed when dropped (its
/// `names.local.tsv`, never read here, names processes on this machine).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = env::temp_dir().join(format!(
            "spinext-timing-crossing-test-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// One harness `run --out dir` with `args`, killed at the timeout;
/// panics unless it exits 0, with its standard error.
fn harness_run(dir: &Path, args: &[&str]) {
    let mut child = Command::new(BIN)
        .arg("run")
        .arg("--out")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the harness starts");
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().expect("the harness's status") {
            break Some(s);
        }
        if start.elapsed() > RUN_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let _ = stdout.join().unwrap();
    let stderr = stderr.join().unwrap();
    let status = status.unwrap_or_else(|| panic!("run {args:?} timed out after {RUN_TIMEOUT:?}"));
    assert!(
        status.success(),
        "run {args:?} exited {:?}:\n{stderr}",
        status.code()
    );
}

fn open(p: &Path) -> std::io::BufReader<std::fs::File> {
    std::io::BufReader::new(std::fs::File::open(p).unwrap())
}

/// `run`'s items of `block`, by name without the block's prefix.
fn items(f: &RunsFile, run: u32, block: &str) -> BTreeMap<String, String> {
    let rec = f.runs.iter().find(|r| r.run == run).expect("the run's row");
    let prefix = format!("{block}::");
    rec.items
        .iter()
        .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|n| (n.to_string(), v.clone())))
        .collect()
}

/// Tiger as the bench loads it on `dims`: strokes outlined at the home
/// view's level; its home view.
fn tiger(dims: (u32, u32)) -> (DemoScene, View) {
    let var = env::var_os(BENCH_SCENES_VAR);
    let (bytes, _) = read_bench(&TIGER, var.as_deref()).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let first = load_scene(TIGER.name, &text, TIGER.home, 0).unwrap();
    let home = View::home(first.home, dims).unwrap();
    let scene = match stroke_level(home.scale) {
        level if level != 0 && TIGER.strokes => {
            load_scene(TIGER.name, &text, TIGER.home, level).unwrap()
        }
        _ => first,
    };
    (scene, home)
}

/// The `SecondBuilt` as items' values, in `COUNTS`' order.
fn values(s: &SecondBuilt) -> Vec<String> {
    vec![
        s.level.to_string(),
        s.placed.to_string(),
        s.placed_segments.to_string(),
        s.refused.to_string(),
        s.uploaded.to_string(),
        s.flats_released.to_string(),
        s.flats_held.to_string(),
        s.flat_bytes_held.to_string(),
    ]
}

/// Two runs of Tiger's `bench-second` unit at one sample a block: the
/// blocks, rows, items and `_T` items as the module says.
#[test]
#[ignore = "h1"]
fn gpu_crossing_blocks_run() {
    if !gate("gpu_crossing_blocks_run") {
        return;
    }
    let var = env::var_os(BENCH_SCENES_VAR);
    if !bench_file(&TIGER, var.as_deref()).0.is_file() {
        eprintln!("SKIPPED: gpu_crossing_blocks_run: Tiger's file is not present");
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dims = (1280, 800);
    let dir = TempDir::new("tiger");
    let args = ["--blocks", "bench-second:tiger-1280x800", "--samples", "1"];
    harness_run(&dir.0, &args);
    harness_run(&dir.0, &args);

    let block = |k: SecondKind| bench_second_block("tiger", dims, k);
    let samples = SamplesFile::read(open(&dir.0.join("samples.tsv"))).unwrap();
    let mut order: Vec<String> = Vec::new();
    for r in samples.samples.iter().filter(|r| r.run == 1) {
        if !order.contains(&r.block) {
            order.push(r.block.clone());
        }
    }
    let want: Vec<String> = second_kinds_of("tiger").into_iter().map(block).collect();
    assert_eq!(order, want, "run 1's blocks in order");

    let summary = SummaryFile::read(open(&dir.0.join("summary.tsv"))).unwrap();
    let rows = |b: &str| -> BTreeSet<String> {
        summary
            .rows
            .iter()
            .filter(|r| r.block == b)
            .map(|r| r.row.clone())
            .collect()
    };
    let crossing = block(SecondKind::Crossing);
    let crossing_rows = rows(&crossing);
    for r in ["frame_wall", "frame_cpu", "prepare_wall", "gpu_cb_plain"] {
        assert!(crossing_rows.contains(r), "crossing lacks {r}");
    }

    let runs = RunsFile::read(open(&dir.0.join("runs.tsv"))).unwrap();
    let crossing_items = items(&runs, 1, &crossing);
    let (scene, home) = tiger(dims);
    let views = crossing_views(home, dims).unwrap();
    let size = SurfaceSize::new(dims.0, dims.1);
    for k in CROSSINGS {
        let b = block(k);
        let what = k.name();
        assert_eq!(rows(&b), crossing_rows, "{what}: rows");
        let one = items(&runs, 1, &b);
        let two = items(&runs, 2, &b);
        assert!(one.contains_key("pixels"), "{what}: no pixels item");
        assert_eq!(one["bound_overflows"], "0", "{what}: bound_overflows");
        let names: BTreeSet<&String> = one.keys().collect();
        let mut want: BTreeSet<String> = crossing_items.keys().cloned().collect();
        want.extend(COUNTS.iter().map(|c| format!("{c}_T")));
        assert_eq!(
            names,
            want.iter().collect::<BTreeSet<_>>(),
            "{what}: item names"
        );
        let back = matches!(k, SecondKind::CrossingBackIn | SecondKind::CrossingBackOut);
        for c in COUNTS {
            for v in ["A", "B", "A2"] {
                let n = format!("{c}_{v}");
                if back && v != "A" {
                    continue;
                }
                assert_eq!(one[&n], crossing_items[&n], "{what}: {n}");
            }
        }
        if back {
            back_check_items(what, &one, &crossing_items);
        }
        let cpu = if back {
            let mut stage = second(RendererKind::Cpu);
            stage.set_levels_kept(2);
            values(
                &crossing_rehearsal(&mut stage, &scene, k, &views, size, TileSize::T16)
                    .unwrap_or_else(|e| panic!("{what} on cpu at levels kept 2: {e}")),
            )
        } else {
            values(&rehearse(RendererKind::Cpu, &scene, k, &views, size))
        };
        for (c, want) in COUNTS.iter().zip(&cpu) {
            let n = format!("{c}_T");
            assert_eq!(one[&n], two[&n], "{what}: {n} across two runs");
            assert_eq!(&one[&n], want, "{what}: {n} against cpu's rehearsal");
        }
        let (before, after, timed) = match k {
            SecondKind::CrossingIn | SecondKind::CrossingBackIn => ("8", "32", "_B"),
            _ => ("32", "8", "_A"),
        };
        assert_eq!(one["level_T"], after, "{what}: level after");
        let setup_last = if timed == "_B" { "_A" } else { "_B" };
        assert_eq!(
            one[&format!("level{setup_last}")],
            before,
            "{what}: level before"
        );
        if back {
            assert_eq!(one["paths_uploaded_T"], "0", "{what}: paths_uploaded_T");
            continue;
        }
        assert_eq!(
            one["paths_uploaded_T"],
            one[&format!("paths_uploaded{timed}")],
            "{what}: paths_uploaded_T"
        );
        let fills_in_view: Vec<&str> = one["fills_in_view"].split(',').collect();
        // fills_in_view is B after A, then A after B.
        let n = if timed == "_B" {
            fills_in_view[0]
        } else {
            fills_in_view[1]
        };
        assert_eq!(one["paths_uploaded_T"], n, "{what}: = fills in view");
    }
}

/// A back block's check frames at levels kept 2 against the `crossing`
/// block's (levels kept 1), whose `_A`, `_B` and `_A2` frames are the
/// same views: `_B` is the same cold crossing but keeps A's level, so it
/// releases nothing and holds both levels; `_A2` returns to A's level, a
/// reversal: it uploads and releases nothing and holds both levels.
fn back_check_items(
    what: &str,
    one: &BTreeMap<String, String>,
    crossing: &BTreeMap<String, String>,
) {
    let num = |m: &BTreeMap<String, String>, n: &str| -> u64 {
        m[n].parse()
            .unwrap_or_else(|e| panic!("{what}: {n} = {}: {e}", m[n]))
    };
    let both =
        |c: &str| (num(crossing, &format!("{c}_A")) + num(crossing, &format!("{c}_B"))).to_string();
    for v in ["B", "A2"] {
        for c in ["level", "fills_placed", "segments_placed", "fills_refused"] {
            let n = format!("{c}_{v}");
            assert_eq!(one[&n], crossing[&n], "{what}: {n}");
        }
        let n = format!("flats_released_{v}");
        assert_eq!(one[&n], "0", "{what}: {n}");
        for c in ["flats_held", "flat_bytes_held"] {
            let n = format!("{c}_{v}");
            assert_eq!(one[&n], both(c), "{what}: {n}, both levels");
        }
    }
    assert_eq!(
        one["paths_uploaded_B"], crossing["paths_uploaded_B"],
        "{what}: paths_uploaded_B"
    );
    assert_eq!(one["paths_uploaded_A2"], "0", "{what}: paths_uploaded_A2");
}
