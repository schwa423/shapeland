// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/019 section 8 (step f0): the rows `timed_frame` gains, the
//! items `early`, `early_deferred` and `chains`, and the `flush-apart`
//! and `bench-paced` blocks, through runs of the harness; macOS only and
//! only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a
//! pass). Harness runs are children of the harness's binary, killed
//! after a timeout, into temporary directories under the system's, one
//! at a time. A case whose scene file is absent prints a skip line.
//!
//! The six rows: `early_cpu`, `gpu_flush`, `gpu_frame`, `early_bubble`,
//! `early_window`, `gpu_gap`. In f0 (no early flush) a `bench` or
//! `bench-second` frame's E is empty: every sample of five of them is 0
//! and `gpu_frame` equals `gpu_cb` (sampled blocks) or `gpu_cb_plain`.
//!
//! - `gpu_bench_rows`: `bench:tiger-1280x800`, two samples a block: every
//!   block (four kinds, sampled and not) has the six rows with the f0
//!   values on every sample, and the items `early` and `early_deferred`
//!   `0,0` and `chains` two counts (B after A, A after B, as the block's
//!   other counts).
//! - `gpu_bench_second_rows`: `bench-second:tiger-1280x800`, one sample
//!   a block: the same on every block of `second_kinds_of("tiger")`.
//! - `gpu_flush_apart_rows`: `flush-apart:tiger-2048x2048`, two samples:
//!   exactly its two blocks, `joined` and `apart`; `joined` has the f0
//!   values; `apart`'s E is its `flush_no_wait`, so on every sample
//!   `early_cpu`, `gpu_flush`, `early_bubble` and `early_window` are
//!   positive and below `frame_wall`, `gpu_gap` at least 0, and
//!   `gpu_frame` is `gpu_cb_plain + gpu_flush`.
//! - `gpu_bench_paced_rows`: `bench-paced:paris-1280x800`, two paced
//!   frames after one of warm-up: exactly its two blocks (`bench`'s
//!   builder and `bench-second`'s), each with the f0 values and the item
//!   `period_ns` 100000000.
//!
//! READING: design/019 section 8 writes the second `bench-paced` block
//! as "`...; second; ...`" after
//! `bench-paced/paris-1280x800/zoom; metal in place; paced 100 ms; no
//! markers`, as it writes `flush-apart`'s second block "`...; apart;
//! ...`" after `flush-apart/tiger-2048x2048/zoom; joined; metal in
//! place; b2b warm; no markers`: the field after the kind, so
//! `bench-paced/paris-1280x800/zoom; second; metal in place; paced 100
//! ms; no markers`.
//!
//! Ignored `f0` until the builder adds the rows, items and units.

#![cfg(target_os = "macos")]

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use spinext_timing::demo::scenes::{BenchScene, PARIS, TIGER};
use spinext_timing::tsv::{RunsFile, SamplesFile};
use spinext_timing::workloads::bench::{
    BENCH_SCENES_VAR, BenchKind, bench_block, bench_file, bench_second_block, kinds_of,
    second_kinds_of,
};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");
/// A run's timeout: state reads, the blocks' checks and warm-ups.
const RUN_TIMEOUT: Duration = Duration::from_secs(300);

/// Held while a case uses the GPU, so that cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

/// The six rows of design/019 section 8.
const SIX: [&str; 6] = [
    "early_cpu",
    "gpu_flush",
    "gpu_frame",
    "early_bubble",
    "early_window",
    "gpu_gap",
];

/// The rows that are 0 on every sample of a frame without an early
/// flush or a flush apart.
const ZERO_IN_F0: [&str; 5] = [
    "early_cpu",
    "gpu_flush",
    "early_bubble",
    "early_window",
    "gpu_gap",
];

/// The rows that are positive in a frame with a flush apart.
const POSITIVE_APART: [&str; 4] = ["early_cpu", "gpu_flush", "early_bubble", "early_window"];

fn gate(case: &str, scene: &BenchScene) -> bool {
    if env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {case}: set {REQUIRE_VAR}=1 to run it");
        return false;
    }
    let var = env::var_os(BENCH_SCENES_VAR);
    if !bench_file(scene, var.as_deref()).0.is_file() {
        eprintln!("SKIPPED: {case}: {}'s file is not present", scene.name);
        return false;
    }
    true
}

/// A temporary directory under the system's, removed when dropped (its
/// `names.local.tsv`, never read here, names processes on this machine).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = env::temp_dir().join(format!(
            "spinext-timing-flush-overlap-test-{}-{tag}",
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

/// What one run wrote: per block, per row, the samples' values in
/// sample order; and per block its items.
struct Ran {
    rows: BTreeMap<String, BTreeMap<String, Vec<f64>>>,
    items: BTreeMap<String, BTreeMap<String, String>>,
}

impl Ran {
    fn read(dir: &Path) -> Ran {
        let samples = SamplesFile::read(open(&dir.join("samples.tsv"))).unwrap();
        let mut by: BTreeMap<String, BTreeMap<String, Vec<(u32, f64)>>> = BTreeMap::new();
        for s in samples.samples.iter().filter(|s| s.run == 1) {
            let Some(v) = s.value_us else { continue };
            by.entry(s.block.clone())
                .or_default()
                .entry(s.row.clone())
                .or_default()
                .push((s.sample, v));
        }
        let rows = by
            .into_iter()
            .map(|(b, rows)| {
                let rows = rows
                    .into_iter()
                    .map(|(r, mut v)| {
                        v.sort_by_key(|&(i, _)| i);
                        (r, v.into_iter().map(|(_, x)| x).collect())
                    })
                    .collect();
                (b, rows)
            })
            .collect();
        let runs = RunsFile::read(open(&dir.join("runs.tsv"))).unwrap();
        let rec = runs.runs.iter().find(|r| r.run == 1).expect("run 1's row");
        let mut items: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for (k, v) in &rec.items {
            if let Some((b, n)) = k.split_once("::") {
                items
                    .entry(b.to_string())
                    .or_default()
                    .insert(n.to_string(), v.clone());
            }
        }
        Ran { rows, items }
    }

    /// The blocks with samples whose names start with `prefix`.
    fn blocks(&self, prefix: &str) -> BTreeSet<String> {
        self.rows
            .keys()
            .filter(|b| b.starts_with(prefix))
            .cloned()
            .collect()
    }

    /// `block`'s samples of `row`, at least one.
    fn row(&self, block: &str, row: &str) -> &[f64] {
        let v = self
            .rows
            .get(block)
            .unwrap_or_else(|| panic!("{block}: no samples"))
            .get(row)
            .unwrap_or_else(|| panic!("{block}: no row {row}"));
        assert!(!v.is_empty(), "{block}: {row} has no sample");
        v
    }

    fn item(&self, block: &str, name: &str) -> &str {
        self.items
            .get(block)
            .and_then(|i| i.get(name))
            .unwrap_or_else(|| panic!("{block}: no item {name}"))
    }
}

/// `block` has the six rows; on each sample the five of
/// [`ZERO_IN_F0`] are 0 and `gpu_frame` equals the render's GPU row
/// `gpu_row`.
#[track_caller]
fn assert_f0_rows(ran: &Ran, block: &str, gpu_row: &str) {
    for r in SIX {
        ran.row(block, r);
    }
    for r in ZERO_IN_F0 {
        for (i, &v) in ran.row(block, r).iter().enumerate() {
            assert_eq!(v, 0.0, "{block}: {r} of sample {i}");
        }
    }
    let frame = ran.row(block, "gpu_frame");
    let gpu = ran.row(block, gpu_row);
    assert_eq!(frame.len(), gpu.len(), "{block}: gpu_frame's samples");
    for (i, (f, g)) in frame.iter().zip(gpu).enumerate() {
        assert_eq!(f, g, "{block}: gpu_frame is not {gpu_row} on sample {i}");
    }
}

/// `block`'s items `early` and `early_deferred` `0,0`, and `chains` two
/// counts, as the block's other counts over its two steady check frames.
#[track_caller]
fn assert_f0_items(ran: &Ran, block: &str) {
    assert_eq!(ran.item(block, "early"), "0,0", "{block}: early");
    assert_eq!(
        ran.item(block, "early_deferred"),
        "0,0",
        "{block}: early_deferred"
    );
    let chains: Vec<&str> = ran.item(block, "chains").split(',').collect();
    assert_eq!(chains.len(), 2, "{block}: chains {chains:?}");
    for c in chains {
        c.parse::<u32>()
            .unwrap_or_else(|_| panic!("{block}: chains {c:?} is not a count"));
    }
}

/// Tiger's `bench` blocks: rows and items with the f0 values.
#[test]
#[ignore = "f0"]
fn gpu_bench_rows() {
    if !gate("gpu_bench_rows", &TIGER) {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("bench");
    harness_run(
        &dir.0,
        &["--blocks", "bench:tiger-1280x800", "--samples", "2"],
    );
    let ran = Ran::read(&dir.0);
    let mut want = BTreeSet::new();
    for &kind in kinds_of("tiger") {
        for sampled in [true, false] {
            want.insert(bench_block("tiger", (1280, 800), kind, sampled));
        }
    }
    assert_eq!(ran.blocks("bench/tiger-1280x800/"), want, "the blocks");
    for b in &want {
        let gpu = if b.ends_with("sampled") {
            "gpu_cb"
        } else {
            "gpu_cb_plain"
        };
        assert_f0_rows(&ran, b, gpu);
        assert_f0_items(&ran, b);
    }
    // A zoom frame prepares every fill, so its render flushes a chain.
    let zoom = bench_block("tiger", (1280, 800), BenchKind::Zoom, false);
    for c in ran.item(&zoom, "chains").split(',') {
        assert!(c.parse::<u32>().unwrap() >= 1, "{zoom}: chains {c}");
    }
}

/// Tiger's `bench-second` blocks: rows and items with the f0 values.
#[test]
#[ignore = "f0"]
fn gpu_bench_second_rows() {
    if !gate("gpu_bench_second_rows", &TIGER) {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("bench-second");
    harness_run(
        &dir.0,
        &["--blocks", "bench-second:tiger-1280x800", "--samples", "1"],
    );
    let ran = Ran::read(&dir.0);
    let want: BTreeSet<String> = second_kinds_of("tiger")
        .into_iter()
        .map(|k| bench_second_block("tiger", (1280, 800), k))
        .collect();
    assert_eq!(
        ran.blocks("bench-second/tiger-1280x800/"),
        want,
        "the blocks"
    );
    for b in &want {
        assert_f0_rows(&ran, b, "gpu_cb_plain");
        assert_f0_items(&ran, b);
    }
}

/// The `flush-apart` blocks: `joined` as f0's frames, `apart` with its
/// flush in E.
#[test]
#[ignore = "f0"]
fn gpu_flush_apart_rows() {
    if !gate("gpu_flush_apart_rows", &TIGER) {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("flush-apart");
    harness_run(&dir.0, &["--blocks", "flush-apart", "--samples", "2"]);
    let ran = Ran::read(&dir.0);
    let joined = "flush-apart/tiger-2048x2048/zoom; joined; metal in place; b2b warm; no markers";
    let apart = "flush-apart/tiger-2048x2048/zoom; apart; metal in place; b2b warm; no markers";
    assert_eq!(
        ran.blocks("flush-apart/"),
        BTreeSet::from([joined.to_string(), apart.to_string()]),
        "the blocks"
    );
    assert_f0_rows(&ran, joined, "gpu_cb_plain");

    for r in SIX {
        ran.row(apart, r);
    }
    let wall = ran.row(apart, "frame_wall");
    for r in POSITIVE_APART {
        let v = ran.row(apart, r);
        assert_eq!(v.len(), wall.len(), "{apart}: {r}'s samples");
        for (i, (&x, &w)) in v.iter().zip(wall).enumerate() {
            assert!(
                x > 0.0 && x < w,
                "{apart}: {r} of sample {i} is {x}, not in (0, frame_wall {w})"
            );
        }
    }
    for (i, &g) in ran.row(apart, "gpu_gap").iter().enumerate() {
        assert!(g >= 0.0 && g.is_finite(), "{apart}: gpu_gap of sample {i}");
    }
    let frame = ran.row(apart, "gpu_frame");
    let plain = ran.row(apart, "gpu_cb_plain");
    let flush = ran.row(apart, "gpu_flush");
    for (i, ((&f, &p), &x)) in frame.iter().zip(plain).zip(flush).enumerate() {
        assert!(
            (f - (p + x)).abs() <= 1e-9 * f.abs().max(1.0),
            "{apart}: gpu_frame {f} is not gpu_cb_plain {p} + gpu_flush {x} on sample {i}"
        );
    }
}

/// The `bench-paced` blocks: the f0 values, paced at 100 ms.
#[test]
#[ignore = "f0"]
fn gpu_bench_paced_rows() {
    if !gate("gpu_bench_paced_rows", &PARIS) {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("bench-paced");
    harness_run(
        &dir.0,
        &[
            "--blocks",
            "bench-paced",
            "--paced-frames",
            "2",
            "--warmup",
            "1",
        ],
    );
    let ran = Ran::read(&dir.0);
    let first = "bench-paced/paris-1280x800/zoom; metal in place; paced 100 ms; no markers";
    let second =
        "bench-paced/paris-1280x800/zoom; second; metal in place; paced 100 ms; no markers";
    assert_eq!(
        ran.blocks("bench-paced/"),
        BTreeSet::from([first.to_string(), second.to_string()]),
        "the blocks"
    );
    for b in [first, second] {
        assert_f0_rows(&ran, b, "gpu_cb_plain");
        ran.row(b, "frame_wall");
        assert_eq!(ran.item(b, "period_ns"), "100000000", "{b}: period_ns");
    }
}
