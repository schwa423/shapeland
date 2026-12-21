// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `baselines` GPU renderers and one harness run (design/009 goal 6
//! and step t7, D-90), macOS and feature `baselines` only, and only with
//! `SPINEXT_REQUIRE_METAL=1` (otherwise each prints a skip line and
//! passes). The cases run one at a time.
//!
//! - `vello_hybrid`'s and the compute `vello`'s frames of
//!   `demo_frames2.rs`'s snippet scene against `cpu`'s under the identity
//!   and a turned view: within the check's bound (the values printed).
//! - One `spinext-timing run --blocks baselines:tiger-1280x800` when
//!   Tiger's file is found (`SPINEXT_BENCH_SCENES`, else the demo's
//!   lookup): exit 0; every block of the unit in `samples.tsv` with rows
//!   `frame_wall` and `frame_cpu`; each block's items in `runs.tsv`
//!   (`diff_mean`, `diff_share_over_32` within the bound, `fills`,
//!   `paths`, `path_commands`, `threads`).
//!
//! The run's files go to a temporary directory under the system's,
//! removed afterwards; its `names.local.tsv` is never read, and no
//! assertion message prints a process name.

#![cfg(all(target_os = "macos", feature = "baselines"))]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use spinext_core::{SurfaceSize, Target, TileSize};
use spinext_timing::demo::frame::{DemoScene, Stage, load_scene};
use spinext_timing::demo::scenes::{Home, TIGER};
use spinext_timing::demo::view::{RendererKind, View};
use spinext_timing::tsv::{RunsFile, SamplesFile};
use spinext_timing::workloads::baselines::{
    DIFF_BOUND, baselines_blocks, pixel_diff, translate, vello_frame, vello_hybrid_frame,
};
use spinext_timing::workloads::bench::{BENCH_SCENES_VAR, bench_file};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");

/// Held while a case uses the GPU.
static GPU: Mutex<()> = Mutex::new(());

/// The harness run's timeout: two state reads, five blocks' warm-up and
/// a few timed frames each, the pixel checks, with a wide margin.
const RUN_TIMEOUT: Duration = Duration::from_secs(400);

/// Whether the case runs; a skip line when it does not.
fn gate(case: &str) -> bool {
    if std::env::var(REQUIRE_VAR).is_ok_and(|v| v == "1") {
        return true;
    }
    eprintln!("GPU case {case} skipped: set {REQUIRE_VAR}=1 to run it");
    false
}

/// `demo_frames2.rs`'s snippet scene.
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

const SIZE: SurfaceSize = SurfaceSize::new(160, 110);

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

/// The identity, and a zoom of 1.7 with a rotation of 30° about the
/// surface's centre.
fn views() -> [(&'static str, View); 2] {
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let mut turned = id;
    assert!(turned.zoom_about(1.7, [80.0, 55.0]));
    assert!(turned.rotate_about(30f64.to_radians(), [80.0, 55.0]));
    [("identity", id), ("turned", turned)]
}

fn cpu_frame(scene: &DemoScene, view: &View) -> Vec<u8> {
    let mut stage = Stage::new(RendererKind::Cpu).unwrap();
    let mut target = Target::new(SIZE);
    stage
        .draw_into(scene, view, scene.background, TileSize::T16, &mut target)
        .unwrap();
    target.into_bytes()
}

/// `vello_hybrid` and the compute `vello` against `cpu` on the snippet:
/// within the bound.
#[test]
#[ignore = "t7b"]
fn gpu_baselines_snippet_within_the_bound() {
    if !gate("gpu_baselines_snippet_within_the_bound") {
        return;
    }
    let _g = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let s = snippet();
    for (name, view) in views() {
        let want = cpu_frame(&s, &view);
        let list = translate(&s, &view).unwrap();
        let frames = [
            (
                "vello_hybrid",
                vello_hybrid_frame(&list, s.background, SIZE).unwrap(),
            ),
            ("vello", vello_frame(&list, s.background, SIZE).unwrap()),
        ];
        for (who, got) in frames {
            let d = pixel_diff(&got, &want).unwrap();
            println!(
                "{who} {name}: diff_mean {:.4}, diff_share_over_32 {:.4}",
                d.mean, d.share_over_32
            );
            assert!(d.share_over_32 <= DIFF_BOUND, "{who} {name}: {d:?}");
        }
    }
}

/// A temporary directory under the system's, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!(
            "spinext-timing-baselines-test-{}-{tag}",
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

/// Runs the harness with `args` to its end, or kills it at the timeout
/// and fails; returns its exit code and standard error.
fn harness(args: &[&str], out: &Path) -> (Option<i32>, String) {
    let mut child = Command::new(BIN)
        .arg("run")
        .arg("--out")
        .arg(out)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the harness starts");
    let mut pipe = child.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = pipe.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if start.elapsed() > RUN_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the harness timed out after {RUN_TIMEOUT:?} and was killed");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    (status.code(), reader.join().unwrap())
}

fn open(p: &Path) -> std::io::BufReader<std::fs::File> {
    std::io::BufReader::new(std::fs::File::open(p).unwrap())
}

/// One run of `baselines:tiger-1280x800` with 5 samples a block, when
/// Tiger's file is found: exit 0, every block with both rows, every
/// block's items.
#[test]
#[ignore = "t7b"]
fn gpu_baselines_tiger_run() {
    if !gate("gpu_baselines_tiger_run") {
        return;
    }
    let var = std::env::var_os(BENCH_SCENES_VAR);
    if !bench_file(&TIGER, var.as_deref()).0.exists() {
        println!("Tiger's file is not found; skipped");
        return;
    }
    let _g = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("tiger");
    let samples = 5;
    let (code, stderr) = harness(
        &[
            "--blocks",
            "baselines:tiger-1280x800",
            "--samples",
            &samples.to_string(),
        ],
        &dir.0,
    );
    assert_eq!(code, Some(0), "the harness exited {code:?}:\n{stderr}");
    let blocks = baselines_blocks("tiger-1280x800");
    assert_eq!(blocks.len(), 5);
    let s = SamplesFile::read(open(&dir.0.join("samples.tsv"))).unwrap();
    for b in &blocks {
        for row in ["frame_wall", "frame_cpu"] {
            let n = s
                .samples
                .iter()
                .filter(|r| &r.block == b && r.row == row && r.value_us.is_some_and(|v| v > 0.0))
                .count();
            assert_eq!(n, samples, "{b} {row}");
        }
    }
    let seen: std::collections::BTreeSet<&str> = s
        .samples
        .iter()
        .map(|r| r.block.as_str())
        .filter(|b| b.starts_with("baselines/"))
        .collect();
    let want: std::collections::BTreeSet<&str> = blocks.iter().map(String::as_str).collect();
    assert_eq!(seen, want);
    let runs = RunsFile::read(open(&dir.0.join("runs.tsv"))).unwrap();
    assert_eq!(runs.runs.len(), 1);
    let items = &runs.runs[0].items;
    let item = |b: &str, k: &str| -> String {
        items
            .get(&format!("{b}::{k}"))
            .unwrap_or_else(|| panic!("{b}: no item {k}"))
            .clone()
    };
    for b in &blocks {
        let mean: f64 = item(b, "diff_mean").parse().unwrap();
        let share: f64 = item(b, "diff_share_over_32").parse().unwrap();
        println!("{b}: diff_mean {mean}, diff_share_over_32 {share}");
        assert!((0.0..=255.0).contains(&mean), "{b}: {mean}");
        assert!((0.0..=DIFF_BOUND).contains(&share), "{b}: {share}");
        for k in ["fills", "paths", "path_commands"] {
            let n: u64 = item(b, k)
                .parse()
                .unwrap_or_else(|e| panic!("{b} {k}: {e}"));
            assert!(n > 0, "{b} {k}");
        }
        let threads = item(b, "threads");
        if b.contains("vello_cpu-t8") {
            assert_eq!(threads, "8", "{b}");
        } else if b.contains("vello_cpu-t1") {
            assert_eq!(threads, "1", "{b}");
        }
    }
}
