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
//!   a block, every block of `second_kinds_of("tiger")`: the `bench`
//!   kinds with the f0 values; the crossing blocks as
//!   [`assert_crossing_block`] says (D-101).
//! - `gpu_flush_apart_rows`: `flush-apart:tiger-2048x2048`, two samples:
//!   exactly its two blocks, `joined` and `apart`; `joined`'s zoom frames
//!   make a T2 flush (design/019 Predictions, Tiger at 2048 × 2048), so
//!   it has [`assert_early_rows`] and [`assert_early_items`] (D-99);
//!   `apart`'s E is its `flush_no_wait`, or with T2 the T2's flush, so on
//!   every sample `early_cpu`, `gpu_flush`, `early_bubble` and
//!   `early_window` are positive and below `frame_wall`, `gpu_gap` at
//!   least 0, and `gpu_frame` is `gpu_cb_plain + gpu_flush`.
//! - `gpu_bench_paced_rows`: `bench-paced:paris-1280x800`, two paced
//!   frames after one of warm-up: exactly its two blocks (`bench`'s
//!   builder and `bench-second`'s), each a Paris zoom frame, which makes
//!   early flushes (D-99): [`assert_early_rows`], [`assert_early_items`],
//!   and the item `period_ns` 100000000.
//!
//! D-99 and D-101 (the owner's approvals): where a block's timed frames
//! make early flushes, its f0 values give way to: the six rows and
//! `frame_wall` present; `early_cpu`, `gpu_flush` and `early_window`
//! above 0 on every sample; `gpu_frame` equal to `gpu_cb_plain +
//! gpu_flush` on every sample, to the tolerance the `apart` block uses
//! (|difference| at most 1e-9 × max(|gpu_frame|, 1)); `early_bubble` and
//! `gpu_gap` present, no value pinned; and the items: an early flush on
//! each check frame (or, for the crossing blocks, on the one that
//! crosses into the zoomed level) and none deferred.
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
    BENCH_SCENES_VAR, BenchKind, SecondKind, bench_block, bench_file, bench_second_block, kinds_of,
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

/// The rows of a frame's early flushes (design/019 section 8).
const POSITIVE_EARLY: [&str; 3] = ["early_cpu", "gpu_flush", "early_window"];

/// On every sample of `block`, `gpu_frame` is `gpu_cb_plain + gpu_flush`
/// to the `apart` block's tolerance (design/019 section 8: `gpu_frame` is
/// the render's GPU row plus the early flushes').
#[track_caller]
fn assert_gpu_frame_sum(ran: &Ran, block: &str) {
    let frame = ran.row(block, "gpu_frame");
    let plain = ran.row(block, "gpu_cb_plain");
    let flush = ran.row(block, "gpu_flush");
    assert_eq!(frame.len(), plain.len(), "{block}: gpu_frame's samples");
    assert_eq!(frame.len(), flush.len(), "{block}: gpu_flush's samples");
    for (i, ((&f, &p), &x)) in frame.iter().zip(plain).zip(flush).enumerate() {
        assert!(
            (f - (p + x)).abs() <= 1e-9 * f.abs().max(1.0),
            "{block}: gpu_frame {f} is not gpu_cb_plain {p} + gpu_flush {x} on sample {i}"
        );
    }
}

/// D-99: `block`'s timed frames each make an early flush. The six rows
/// and `frame_wall` are present; on every sample `early_cpu`, `gpu_flush`
/// and `early_window` are above 0 (E holds the early flushes, every one
/// complete after the frame's wait); `gpu_frame` is the sum
/// ([`assert_gpu_frame_sum`]); `early_bubble` and `gpu_gap` are not
/// pinned.
#[track_caller]
fn assert_early_rows(ran: &Ran, block: &str) {
    for r in SIX {
        ran.row(block, r);
    }
    let wall = ran.row(block, "frame_wall");
    for r in POSITIVE_EARLY {
        let v = ran.row(block, r);
        assert_eq!(v.len(), wall.len(), "{block}: {r}'s samples");
        for (i, &x) in v.iter().enumerate() {
            assert!(
                x > 0.0 && x.is_finite(),
                "{block}: {r} of sample {i} is {x}, not above 0"
            );
        }
    }
    assert_gpu_frame_sum(ran, block);
}

/// `block`'s `early_deferred` `0,0` and `chains` two counts.
#[track_caller]
fn assert_none_deferred(ran: &Ran, block: &str) {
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

/// `block`'s `early` item's counts (its two steady check frames).
#[track_caller]
fn early_counts(ran: &Ran, block: &str) -> Vec<u32> {
    let early: Vec<u32> = ran
        .item(block, "early")
        .split(',')
        .map(|c| {
            c.parse()
                .unwrap_or_else(|_| panic!("{block}: early {c:?} is not a count"))
        })
        .collect();
    assert_eq!(early.len(), 2, "{block}: early {early:?}");
    early
}

/// D-99: at least one early flush on each of `block`'s two steady check
/// frames, none deferred.
#[track_caller]
fn assert_early_items(ran: &Ran, block: &str) {
    for (i, n) in early_counts(ran, block).into_iter().enumerate() {
        assert!(n >= 1, "{block}: no early flush on check frame {i}");
    }
    assert_none_deferred(ran, block);
}

/// D-101: a crossing block of `bench-second:tiger-1280x800`.
///
/// What its counts cover (`bench_second.rs`, `crossing.rs`): the items
/// `early`, `early_deferred` and `chains` are the check's steady frames,
/// B after A (into home × `CROSS_ZOOM`, a level crossing) and A after B
/// (back to home), for every crossing kind; they are not the timed
/// frames. A sample is one timed frame. For `crossing` the timed frames
/// alternate the two views after a warm-up whose length the host decides
/// by timing, so which view a sample shows is not fixed by the block. For
/// the four kinds with set-up the timed frame is always one view after
/// the same set-up: B (4 × home) for `crossing-in` and
/// `crossing-back-in`, A (home) for `crossing-out` and
/// `crossing-back-out`. So the item can read `1,0` while an `-out`
/// block's rows are 0: the item's 1 is the check's B frame, the rows are
/// the timed A frames.
///
/// Which frames make an early flush: a frame at 4 × home passes the floor
/// (the main session's ruling in `spinext/steps/f3.md`: "Tiger 1280 ×
/// 800's crossing blocks, timed at 4 times the home view, pass the
/// floor"); a frame at home does not (design/019 Predictions, "No early
/// flush": 352,017 to 353,411 pieces at 1280 × 800 in `bench-second`).
/// For a waiting caller the count is fixed by the calls (section 2).
///
/// Asserted: the item's first count at least 1 and none deferred; on
/// every sample `gpu_frame` is the sum ([`assert_gpu_frame_sum`]); for
/// the `-in` kinds [`assert_early_rows`]; for the `-out` kinds the f0
/// rows. For `crossing`, each sample either has an early flush
/// (`early_cpu`, `gpu_flush`, `early_window` above 0) or has the five f0
/// zeros: which, is the view's, not pinned. Not pinned: the item's second
/// count (the check's A after B, whose bound depends on the level kept
/// and on the home figure above, not on the block's construction).
#[track_caller]
fn assert_crossing_block(ran: &Ran, block: &str, kind: SecondKind) {
    assert!(
        early_counts(ran, block)[0] >= 1,
        "{block}: no early flush on the check frame that crosses into 4 × home"
    );
    assert_none_deferred(ran, block);
    match kind {
        SecondKind::CrossingIn | SecondKind::CrossingBackIn => assert_early_rows(ran, block),
        SecondKind::CrossingOut | SecondKind::CrossingBackOut => {
            assert_f0_rows(ran, block, "gpu_cb_plain");
            assert_gpu_frame_sum(ran, block);
        }
        SecondKind::Crossing => {
            for r in SIX {
                ran.row(block, r);
            }
            let rows: Vec<&[f64]> = ZERO_IN_F0.iter().map(|r| ran.row(block, r)).collect();
            let early: Vec<&[f64]> = POSITIVE_EARLY.iter().map(|r| ran.row(block, r)).collect();
            for i in 0..ran.row(block, "frame_wall").len() {
                let none = rows.iter().all(|v| v[i] == 0.0);
                let made = early.iter().all(|v| v[i] > 0.0 && v[i].is_finite());
                assert!(
                    none || made,
                    "{block}: sample {i} is neither a frame without an early flush (five rows \
                     0) nor one with ({POSITIVE_EARLY:?} above 0)"
                );
            }
            assert_gpu_frame_sum(ran, block);
        }
        SecondKind::Bench(_) => panic!("{block}: not a crossing block"),
    }
}

/// Tiger's `bench` blocks: rows and items with the f0 values.
#[test]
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

/// Tiger's `bench-second` blocks: the `bench` kinds with the f0 values,
/// the crossing blocks as [`assert_crossing_block`] says.
#[test]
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
    let kinds = second_kinds_of("tiger");
    let want: BTreeSet<String> = kinds
        .iter()
        .map(|&k| bench_second_block("tiger", (1280, 800), k))
        .collect();
    assert_eq!(
        ran.blocks("bench-second/tiger-1280x800/"),
        want,
        "the blocks"
    );
    for k in kinds {
        let b = bench_second_block("tiger", (1280, 800), k);
        match k {
            SecondKind::Bench(_) => {
                assert_f0_rows(&ran, &b, "gpu_cb_plain");
                assert_f0_items(&ran, &b);
            }
            _ => assert_crossing_block(&ran, &b, k),
        }
    }
}

/// The `flush-apart` blocks: `joined` as f0's frames, `apart` with its
/// flush in E.
#[test]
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
    assert_early_rows(&ran, joined);
    assert_early_items(&ran, joined);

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

/// The `bench-paced` blocks: early flushes on every frame, paced at 100
/// ms.
#[test]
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
        assert_early_rows(&ran, b);
        assert_early_items(&ran, b);
        assert_eq!(ran.item(b, "period_ns"), "100000000", "{b}: period_ns");
    }
}
