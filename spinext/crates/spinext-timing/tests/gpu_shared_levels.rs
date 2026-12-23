// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `shared-levels` blocks on `metal` (design/027 section 5, step s2),
//! macOS only and only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip
//! line and a pass; with it a Metal device is required). Harness runs are
//! children of the harness's binary, killed after a timeout, into
//! temporary directories under the system's, one at a time.
//!
//! - `gpu_setup_leaves_no_render_time`: the set-up on `metal`, and the
//!   rehearsals' counts against `cpu`'s.
//! - `gpu_tiger_blocks_beside_bench_second`: one run of both groups on
//!   Tiger: the blocks, their rows and items.
//! - `gpu_paris_blocks`: a run of Paris's unit: its items against counts
//!   from the loaded scene, at the group's own setting.
//!
//! The harness cases read the setting from `SHARED_LEVELS_CAP`, so step
//! s3's change of it leaves them as they are.

#![cfg(target_os = "macos")]

mod shared_common;
mod shared_levels_common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use shared_common::{BENCH, bench, snippet};
use shared_levels_common::{CAP, DRAWS, Want, wanted};
use spinext_core::{SurfaceSize, TileSize};
use spinext_metal::renderer::testing::Hooks;
use spinext_timing::demo::frame::DemoRenderer;
use spinext_timing::demo::scenes::{BenchScene, PARIS, TIGER};
use spinext_timing::demo::view::{RendererKind, View};
use spinext_timing::tsv::{RunsFile, SamplesFile, SummaryFile};
use spinext_timing::workloads::bench::{
    BENCH_SCENES_VAR, BenchKind, SecondKind, bench_file, bench_second_block, crossing_views,
};
use spinext_timing::workloads::shared_levels::blocks::{
    shared_rehearsal, shared_setup, shared_stage,
};
use spinext_timing::workloads::shared_levels::{
    SHARED_LEVELS_CAP, SharedKind, shared_levels_block,
};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");
/// A run's timeout: state reads, and each block's check and warm-up;
/// Paris's `simd` reference is the longest part.
const RUN_TIMEOUT: Duration = Duration::from_secs(300);
/// The units' surface.
const DIMS: (u32, u32) = (1280, 800);

/// Held while a case uses the GPU, so that cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

fn gate(case: &str) -> bool {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {case}: set {REQUIRE_VAR}=1 to run it");
        return false;
    }
    true
}

/// Whether `scene`'s file is present, else a skip line.
fn present(case: &str, scene: &BenchScene) -> bool {
    let var = std::env::var_os(BENCH_SCENES_VAR);
    let there = bench_file(scene, var.as_deref()).0.is_file();
    if !there {
        eprintln!("SKIPPED: {case}: {}'s file is not present", scene.name);
    }
    there
}

/// For every kind with a set-up, on the snippet, with the setting off, at
/// s3's cap and at a cap of 0: `shared_setup` leaves no render time for
/// the timed frame to report; the rehearsal's counts are `cpu`'s; the
/// renderer's `bound_overflows` is 0.
///
/// Mutations caught: the set-up's render times left, so that its GPU time
/// would be in a timed row; a set-up frame not waited for or its rasters
/// not released before the next; a retired shared flat still read.
#[test]
#[ignore = "sl2"]
fn gpu_setup_leaves_no_render_time() {
    if !gate("gpu_setup_leaves_no_render_time") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dims = (300, 200);
    let size = SurfaceSize::new(dims.0, dims.1);
    let scene = snippet();
    let home = View::home(scene.home, dims).unwrap();
    let views = crossing_views(home, dims).unwrap();
    for cap in [None, Some(CAP), Some(0)] {
        for (kind, _) in DRAWS {
            let what = format!("{}, cap {cap:?}", kind.name());
            let mut metal = shared_stage(RendererKind::Metal, cap).unwrap();
            let tile = TileSize::T16;
            shared_setup(&mut metal, &scene, kind, &views, size, tile).unwrap();
            let DemoRenderer::Metal(m) = metal.renderer() else {
                panic!("{what}: a metal stage");
            };
            let left = m.take_render_times().len();
            assert_eq!(left, 0, "{what}: render times left");
            let mut cpu = shared_stage(RendererKind::Cpu, cap).unwrap();
            let want = shared_rehearsal(&mut cpu, &scene, kind, &views, size, tile).unwrap();
            for round in 0..2 {
                let got = shared_rehearsal(&mut metal, &scene, kind, &views, size, tile);
                assert_eq!(got.unwrap(), want, "{what}: round {round}");
            }
            let DemoRenderer::Metal(m) = metal.renderer() else {
                panic!("{what}: a metal stage");
            };
            m.flush();
            assert_eq!(m.bound_overflows(), 0, "{what}: bound_overflows");
        }
    }
}

/// A temporary directory under the system's, removed when dropped (its
/// `names.local.tsv`, never read here, names processes on this machine).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!(
            "spinext-timing-shared-levels-test-{}-{tag}",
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

/// What a harness run wrote.
struct Ran {
    runs: RunsFile,
    samples: SamplesFile,
    summary: SummaryFile,
}

/// One harness run of `blocks`, one sample a block, killed at the
/// timeout; panics unless it exits 0, with its standard error.
fn harness_run(blocks: &str) -> Ran {
    let dir = TempDir::new(&blocks.replace([':', ','], "-"));
    let mut child = Command::new(BIN)
        .args(["run", "--samples", "1", "--blocks", blocks, "--out"])
        .arg(&dir.0)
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
    let status = status.unwrap_or_else(|| panic!("{blocks}: timed out after {RUN_TIMEOUT:?}"));
    let code = status.code();
    assert!(status.success(), "{blocks} exited {code:?}:\n{stderr}");
    let open = |f: &str| {
        let f = std::fs::File::open(Path::new(&dir.0).join(f)).unwrap();
        std::io::BufReader::new(f)
    };
    Ran {
        runs: RunsFile::read(open("runs.tsv")).unwrap(),
        samples: SamplesFile::read(open("samples.tsv")).unwrap(),
        summary: SummaryFile::read(open("summary.tsv")).unwrap(),
    }
}

impl Ran {
    /// The blocks whose names start with `group`, in the order run.
    fn blocks(&self, group: &str) -> Vec<String> {
        let mut order: Vec<String> = Vec::new();
        for r in &self.samples.samples {
            if r.block.starts_with(group) && !order.contains(&r.block) {
                order.push(r.block.clone());
            }
        }
        order
    }

    /// `block`'s rows.
    fn rows(&self, block: &str) -> BTreeSet<String> {
        let of = self.summary.rows.iter().filter(|r| r.block == block);
        of.map(|r| r.row.clone()).collect()
    }

    /// `block`'s items, by name without the block's prefix.
    fn items(&self, block: &str) -> BTreeMap<String, String> {
        let prefix = format!("{block}::");
        let [run] = &self.runs.runs[..] else {
            panic!("one run");
        };
        run.items
            .iter()
            .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|n| (n.to_string(), v.clone())))
            .collect()
    }
}

/// The items of the check's and the rehearsal's frames, against what the
/// loaded scene says they should count at the group's setting; the hashes
/// of A's two frames equal, B's another.
fn check_items(ran: &Ran, scene: &BenchScene, case: &str) {
    let (demo, home) = bench(scene, BENCH, case).expect("present");
    let views = crossing_views(home, DIMS).unwrap();
    let cap = SHARED_LEVELS_CAP;
    let check = wanted(&demo, &views, &[0, 1, 0], DIMS, cap);
    for (kind, draws) in DRAWS {
        let block = shared_levels_block(scene.name, DIMS, kind);
        let items = ran.items(&block);
        let timed = *wanted(&demo, &views, draws, DIMS, cap).last().unwrap();
        let frames = [
            ("A", check[0]),
            ("B", check[1]),
            ("A2", check[2]),
            ("T", timed),
        ];
        for (f, want) in frames {
            let count = |n: &str| -> usize {
                let n = format!("{n}_{f}");
                items[&n].parse().unwrap_or_else(|e| panic!("{n}: {e}"))
            };
            assert_eq!(count("fills_refused"), 0, "{block}, {f}");
            let got = Want {
                level: count("level") as f64,
                placed: count("fills_placed"),
                uploaded: count("paths_uploaded"),
                released: count("flats_released"),
                held: count("flats_held"),
                bytes: count("flat_bytes_held") as u64,
                shared: count("flats_shared"),
                cap_retired: count("flats_cap_retired"),
            };
            assert_eq!(got, want, "{block}, {f}");
        }
        assert_eq!(items["bound_overflows"], "0", "{block}");
        let fnv = |f: &str| &items[&format!("frame_fnv_{f}")];
        assert_eq!(fnv("A"), fnv("A2"), "{block}: A drawn twice");
        assert_ne!(fnv("A"), fnv("B"), "{block}: A and B");
    }
}

/// One run of both groups' Tiger units. The four blocks of the group, in
/// order. For the kinds `bench-second` has: the same rows; its items, the
/// same but for `pixels` and `note` and the host's own, and the new ones.
/// `out-seen`'s item and row names are `in-cold`'s. Tiger has no path
/// without a curve, so all of this holds whatever the setting.
///
/// Mutations caught: the unit not run or its blocks named or ordered
/// otherwise; a block timed with markers, or paced; a timed frame's rows
/// other than `bench-second`'s; `bench-second` with the group's items.
#[test]
#[ignore = "sl2"]
fn gpu_tiger_blocks_beside_bench_second() {
    let case = "gpu_tiger_blocks_beside_bench_second";
    if !gate(case) || !present(case, &TIGER) {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let ran = harness_run("shared-levels:tiger-1280x800,bench-second:tiger-1280x800");
    let ours = |k| shared_levels_block("tiger", DIMS, k);
    let names = SharedKind::ALL.map(ours);
    assert_eq!(ran.blocks("shared-levels/"), names, "the blocks");
    // The host's items of each block's timing.
    let host = |n: &str| ["warmup_frames", "p_share", "qos"].contains(&n);
    let is_new = |n: &str| {
        let new = ["flats_shared_", "flats_cap_retired_", "frame_fnv_"];
        new.iter().any(|p| n.starts_with(p))
    };
    for (kind, theirs) in [
        (SharedKind::InCold, SecondKind::CrossingIn),
        (SharedKind::OutCold, SecondKind::CrossingOut),
        (SharedKind::Zoom, SecondKind::Bench(BenchKind::Zoom)),
    ] {
        let what = kind.name();
        let theirs = bench_second_block("tiger", DIMS, theirs);
        let block = ours(kind);
        assert!(ran.rows(&block).contains("frame_wall"), "{what}: rows");
        assert_eq!(ran.rows(&block), ran.rows(&theirs), "{what}: rows");
        let mut old = ran.items(&block);
        old.retain(|n, _| !is_new(n));
        let want = ran.items(&theirs);
        assert!(!want.keys().any(|n| is_new(n)), "{theirs}: new items");
        let keys = |m: &BTreeMap<String, String>| m.keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&old), keys(&want), "{what}: the items' names");
        for (n, v) in old {
            if !host(&n) && n != "pixels" && n != "note" {
                assert_eq!(v, want[&n], "{what}: {n}");
            }
        }
    }
    let names_of = |k| ran.items(&ours(k)).into_keys().collect::<Vec<_>>();
    let (seen, cold) = (SharedKind::OutSeen, SharedKind::InCold);
    assert_eq!(names_of(seen), names_of(cold), "out-seen: the items");
    assert_eq!(
        ran.rows(&ours(seen)),
        ran.rows(&ours(cold)),
        "out-seen: rows"
    );
    check_items(&ran, &TIGER, case);
}

/// Paris's unit: every count of its check's and its timed frames, against
/// the loaded scene, at the group's setting; the hashes of the check's
/// frames the same in every block but `zoom`.
///
/// Mutations caught: as `rehearsals_by_hand`, in the blocks as run; a
/// constant that the blocks do not read, once step s3 sets it.
#[test]
#[ignore = "sl2"]
fn gpu_paris_blocks() {
    let case = "gpu_paris_blocks";
    if !gate(case) || !present(case, &PARIS) {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let ran = harness_run("shared-levels:paris-1280x800");
    let ours = SharedKind::ALL.map(|k| shared_levels_block("paris", DIMS, k));
    assert_eq!(ran.blocks(""), ours, "the blocks, and no others");
    check_items(&ran, &PARIS, case);
    let hashes = |b: &str| {
        let items = ran.items(b);
        ["A", "B", "A2"].map(|f| items[&format!("frame_fnv_{f}")].clone())
    };
    assert_eq!(hashes(&ours[0]), hashes(&ours[1]));
    assert_eq!(hashes(&ours[0]), hashes(&ours[2]));
}
