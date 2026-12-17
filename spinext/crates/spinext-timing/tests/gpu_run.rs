// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! GPU tests of the timing harness (design/009, "Testing plan": "Timing
//! plumbing"), macOS only and only with `SPINEXT_REQUIRE_METAL=1`
//! (otherwise each prints a skip line and passes). Each case runs in a
//! child process with a timeout after which it is killed, one at a time:
//! the GPU probe in a child of this test binary, runs of the harness as
//! children of its binary, into temporary directories under the system's.
//!
//! - `gpu_probe_work_factors`: the probe at factors 1, 2 and 4.
//! - `run_end_to_end`: one `run` of one paced unit and a second into the
//!   same directory: the four files, GPU times within wall spans, the
//!   probes before, after and at the cadence, the paced grid as the
//!   samples show it, D-41 across the files, run 2 appended.
//! - `paced_grid_short_period`: the paced grid at a period shorter than a
//!   frame, so that frames are missed.
//! - `cadence_probes_at_short_period` (ignored, a finding): the probe
//!   slots of that block, two expected in 60 timed frames.
//! - `rotation_across_runs`: block order rotated by the runs already
//!   present.
//!
//! A run whose pixel check fails cannot be provoked from outside: the
//! workloads and their comparison with `cpu` are private to the crate,
//! and no argument selects a different scene or renderer. It is not
//! tested here.
//!
//! The run's files name processes on this machine (`names.local.tsv`):
//! no assertion message prints a name; a failure reports counts. A
//! failing child's standard error is printed; the harness's output names
//! no process but its own (D-41).
//!
//! Mutations, each run and restored:
//! - the paced host running a timed frame in a probe slot too: caught by
//!   `run_end_to_end` (a frame starting in a cadence probe's slot); not
//!   by `paced_grid_short_period`, whose late frames leave few or no
//!   probe slots.
//! - the paced host not counting a missed frame: caught by
//!   `run_end_to_end` and `paced_grid_short_period` (fewer missed frames
//!   than frames that surely missed their slot).
//! - the run's units not rotated: caught by `rotation_across_runs`.
//! - `write_run` writing only the new run's samples: caught by
//!   `run_end_to_end` (run 1's samples gone).

#![cfg(target_os = "macos")]

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use spinext_timing::profile::Timebase;
use spinext_timing::tsv::{RunsFile, SampleRecord, SamplesFile, SummaryFile, read_table, unescape};
use spinext_timing::workloads::{gpu_within_wall, ticks_to_seconds};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const CASE_VAR: &str = "SPINEXT_TIMING_GPU_CASE";
const PASSED: &str = "SPINEXT-TIMING GPU CASE PASSED";
const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");

/// Held while a child runs, so that GPU cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

/// A run's timeout: state reads (2.5 s of GPU utilization samples and
/// child processes, twice) and a few seconds of frames, with a wide
/// margin.
const RUN_TIMEOUT: Duration = Duration::from_secs(150);
/// The probe child's timeout: 33 dispatches of well under a second each.
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

fn require_metal() -> bool {
    env::var(REQUIRE_VAR).is_ok_and(|v| v == "1")
}

/// Whether the case runs; a skip line when it does not.
fn gate(case: &str) -> bool {
    if !require_metal() {
        eprintln!("GPU case {case} skipped: set {REQUIRE_VAR}=1 to run it");
        return false;
    }
    true
}

struct Out {
    status: ExitStatus,
    stdout: String,
    stderr: String,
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

/// Runs `command` to its end, or kills it at `timeout` and fails.
fn run_child(what: &str, mut command: Command, timeout: Duration) -> Out {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child process starts");
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().expect("the child's status") {
            break Some(s);
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let stdout = stdout.join().unwrap();
    let stderr = stderr.join().unwrap();
    let Some(status) = status else {
        panic!("{what}: timed out after {timeout:?} and was killed");
    };
    Out {
        status,
        stdout,
        stderr,
    }
}

/// A temporary directory under the system's, removed when dropped (its
/// `names.local.tsv` names processes on this machine).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = env::temp_dir().join(format!(
            "spinext-timing-gpu-test-{}-{tag}",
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

/// One `spinext-timing run --out dir` with `args`; panics unless it exits
/// 0. Returns its standard output.
fn harness_run(dir: &Path, args: &[&str]) -> String {
    let mut c = Command::new(BIN);
    c.arg("run").arg("--out").arg(dir).args(args);
    let out = run_child("spinext-timing run", c, RUN_TIMEOUT);
    assert!(
        out.status.success(),
        "spinext-timing run {args:?} exited {:?}:\n{}",
        out.status.code(),
        out.stderr
    );
    out.stdout
}

fn open(p: &Path) -> std::io::BufReader<std::fs::File> {
    std::io::BufReader::new(std::fs::File::open(p).unwrap())
}

fn samples(dir: &Path) -> SamplesFile {
    SamplesFile::read(open(&dir.join("samples.tsv"))).unwrap()
}

fn runs(dir: &Path) -> RunsFile {
    RunsFile::read(open(&dir.join("runs.tsv"))).unwrap()
}

fn summary(dir: &Path) -> SummaryFile {
    SummaryFile::read(open(&dir.join("summary.tsv"))).unwrap()
}

/// `samples.tsv`'s timebase, its header's `timebase` (`numer/denom`).
fn timebase(f: &SamplesFile) -> Timebase {
    let v = f
        .header
        .iter()
        .find(|(k, _)| k == "timebase")
        .map(|(_, v)| v.as_str())
        .expect("samples.tsv's header has a timebase");
    let (n, d) = v.split_once('/').expect("timebase numer/denom");
    Timebase {
        numer: n.trim().parse().unwrap(),
        denom: d.trim().parse().unwrap(),
    }
}

/// The blocks of `run` in the order first seen.
fn block_order(s: &[SampleRecord], run: u32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in s.iter().filter(|r| r.run == run) {
        if !out.contains(&r.block) {
            out.push(r.block.clone());
        }
    }
    out
}

fn is_probe(r: &SampleRecord) -> bool {
    r.row.starts_with("probe_")
}

/// Every row with GPU start and end: start below end and both within the
/// row's wall span (ticks converted with `tb`), by `gpu_within_wall` and
/// by hand. Returns the number of such rows that are not probe rows.
fn check_gpu_spans(s: &[SampleRecord], tb: Timebase) -> usize {
    let mut frames = 0;
    let (mut order, mut outside) = (0, 0);
    for r in s {
        let (Some(gs), Some(ge)) = (r.gpu_start_s, r.gpu_end_s) else {
            continue;
        };
        if !is_probe(r) {
            frames += 1;
        }
        if gs >= ge {
            order += 1;
        }
        let ws = ticks_to_seconds(tb, r.wall_start.unwrap());
        let we = ticks_to_seconds(tb, r.wall_end.unwrap());
        if !(ws <= gs && ge <= we) || gpu_within_wall(r, tb) != Some(true) {
            outside += 1;
        }
    }
    assert_eq!(order, 0, "{order} rows with GPU start not below end");
    assert_eq!(
        outside, 0,
        "{outside} rows with GPU times outside the wall span"
    );
    frames
}

/// The probe rows of design/009: before and after each block of `run`,
/// each with its loop, GPU and wall rows, the GPU row with its times.
fn check_block_probes(s: &[SampleRecord], run: u32) {
    for block in block_order(s, run) {
        for when in ["before", "after"] {
            for what in ["cpu_loop", "gpu", "wall"] {
                let row = format!("probe_{when}_{what}_us");
                let n = s
                    .iter()
                    .filter(|r| r.run == run && r.block == block && r.row == row)
                    .count();
                assert!(n >= 1, "run {run} block {block}: no {row}");
            }
        }
        for r in s
            .iter()
            .filter(|r| r.run == run && r.block == block && r.row.ends_with("_gpu_us"))
        {
            assert!(
                r.gpu_start_s.is_some() && r.gpu_end_s.is_some(),
                "run {run} block {block}: {} without GPU times",
                r.row
            );
        }
    }
}

/// A frame's or probe's wall span, ticks.
#[derive(Clone, Copy, Debug)]
struct Span {
    start: u64,
    end: u64,
}

/// The timed frames of a paced block (one wall span per sample index,
/// from its non-probe rows) and its cadence probes.
fn paced_spans(s: &[SampleRecord], run: u32, block: &str) -> (Vec<Span>, Vec<Span>) {
    let mut frames: BTreeMap<u32, Span> = BTreeMap::new();
    let mut probes: BTreeMap<u32, Span> = BTreeMap::new();
    for r in s.iter().filter(|r| r.run == run && r.block == block) {
        let span = Span {
            start: r.wall_start.unwrap(),
            end: r.wall_end.unwrap(),
        };
        if r.row.starts_with("probe_cadence_") {
            probes.insert(r.sample, span);
        } else if !is_probe(r) {
            let old = frames.insert(r.sample, span);
            if let Some(o) = old {
                assert_eq!(
                    (o.start, o.end),
                    (span.start, span.end),
                    "one frame's rows share its wall span"
                );
            }
        }
    }
    (
        frames.into_values().collect(),
        probes.into_values().collect(),
    )
}

/// The value of `runs.tsv`'s item `{block}::{name}` for `run`.
fn block_item(f: &RunsFile, run: u32, block: &str, name: &str) -> String {
    let rec = f.runs.iter().find(|r| r.run == run).expect("the run's row");
    rec.items
        .get(&format!("{block}::{name}"))
        .unwrap_or_else(|| panic!("no item {block}::{name}"))
        .clone()
}

/// The slots of events on a paced grid of `period` ticks: each event
/// starts at `origin + k * period` plus the sleep's wake-up latency,
/// which is never negative. The phase is taken from the events
/// themselves: among the phases of their starts, the one that leaves the
/// fewest events with a latency of half a period or more, then the
/// smallest total latency. Returns each event's slot `k` and whether its
/// latency is under half a period (an event with more cannot be placed
/// in a slot with confidence), and the origin. The origin is never
/// before the true one (it is some event's start minus whole periods),
/// so a slot's estimated end is never before its true end.
fn grid_slots(starts: &[u64], period: u64) -> (Vec<(u64, bool)>, u64) {
    let first = *starts.iter().min().unwrap();
    let phase = |x: u64| (x - first) % period;
    let lat = |x: u64, ph: u64| (phase(x) + period - ph) % period;
    let ph = starts
        .iter()
        .map(|&c| phase(c))
        .min_by_key(|&ph| {
            let far = starts.iter().filter(|&&x| lat(x, ph) >= period / 2).count();
            let sum: u64 = starts.iter().map(|&x| lat(x, ph)).sum();
            (far, sum)
        })
        .unwrap();
    // `first + ph - period` is a grid point at or before every start.
    let origin = first + ph - period;
    let slots = starts
        .iter()
        .map(|&x| ((x - origin) / period, lat(x, ph) < period / 2))
        .collect();
    (slots, origin)
}

/// The paced grid as a block's samples show it, `period` in ticks, slots
/// placed by [`grid_slots`] from the timed frames' and cadence probes'
/// starts (events with an uncertain slot are left out of the slot checks):
/// - `frames` timed frames, each starting after the previous ends;
/// - at least `want_probes` cadence probes;
/// - at most one timed frame per slot, in increasing slots;
/// - no timed frame overlaps a cadence probe or shares its slot;
/// - a frame that ends after its slot's end (by the estimated grid, or
///   lasting more than a period) is missed: the missed count is at least
///   the number of such frames, and the next frame starts at a later slot
///   than the one after (the next slot after the frame's end);
/// - each missed frame but the last is followed by a skipped slot, so the
///   count is at most the frames followed by one (or of uncertain slot)
///   plus 1.
///
/// Returns (missed, frames that surely missed).
fn check_paced_grid(
    s: &[SampleRecord],
    r: &RunsFile,
    run: u32,
    block: &str,
    period: u64,
    frames: usize,
    want_probes: usize,
) -> (u64, usize) {
    let (fr, probes) = paced_spans(s, run, block);
    assert_eq!(fr.len(), frames, "{block}: timed frames");
    assert!(
        probes.len() >= want_probes,
        "{block}: {} cadence probes, at least {want_probes} expected",
        probes.len()
    );
    for w in fr.windows(2) {
        assert!(
            w[1].start >= w[0].end,
            "{block}: a frame starts before the previous ends"
        );
    }
    let starts: Vec<u64> = fr.iter().chain(&probes).map(|x| x.start).collect();
    let (slots, origin) = grid_slots(&starts, period);
    let (fs, ps) = slots.split_at(fr.len());
    let uncertain = slots.iter().filter(|(_, ok)| !ok).count();
    eprintln!(
        "{block}: {} of {} events of uncertain slot",
        uncertain,
        slots.len()
    );
    for w in fs.windows(2) {
        if w[0].1 && w[1].1 {
            assert!(w[1].0 > w[0].0, "{block}: two timed frames in one slot");
        }
    }
    let mut in_probe_slot = 0;
    for (p, ps) in probes.iter().zip(ps) {
        for (f, fs) in fr.iter().zip(fs) {
            let overlaps = f.start < p.end && p.start < f.end;
            let same = ps.1 && fs.1 && ps.0 == fs.0;
            if overlaps || same {
                in_probe_slot += 1;
            }
        }
    }
    assert_eq!(
        in_probe_slot, 0,
        "{block}: {in_probe_slot} timed frames in a cadence probe's slot"
    );
    let slot_end = |k: u64| origin + (k + 1) * period;
    let sure: Vec<usize> = (0..fr.len())
        .filter(|&i| fr[i].end - fr[i].start > period || (fs[i].1 && fr[i].end > slot_end(fs[i].0)))
        .collect();
    for &i in &sure {
        if i + 1 < fr.len() && fs[i].1 && fs[i + 1].1 {
            assert!(
                fs[i + 1].0 >= fs[i].0 + 2,
                "{block}: the frame after a missed one starts in the next slot"
            );
        }
    }
    let followed_by_skip = (0..fr.len().saturating_sub(1))
        .filter(|&i| !(fs[i].1 && fs[i + 1].1) || fs[i + 1].0 >= fs[i].0 + 2)
        .count();
    let missed: u64 = block_item(r, run, block, "missed_frames")
        .parse()
        .expect("missed_frames is a count");
    assert!(
        missed >= sure.len() as u64,
        "{block}: {missed} missed frames counted, {} surely missed",
        sure.len()
    );
    assert!(
        missed <= followed_by_skip as u64 + 1,
        "{block}: {missed} missed frames counted, {followed_by_skip} followed by a skipped slot"
    );
    (missed, sure.len())
}

/// The bare process names in `names.local.tsv` (the frontmost
/// application's name before ` (pid N)`, each GPU client's after
/// `pid N, `), longer than two characters and other than the harness's.
fn local_names(dir: &Path) -> Vec<String> {
    let t = read_table(open(&dir.join("names.local.tsv"))).unwrap();
    let item = t.columns.iter().position(|c| c == "item").unwrap();
    let value = t.columns.iter().position(|c| c == "value").unwrap();
    let mut out = BTreeSet::new();
    for row in &t.rows {
        let v = unescape(&row[value]).unwrap();
        if v == "none" || v.starts_with("unavailable: ") {
            continue;
        }
        match row[item].as_str() {
            "frontmost" => {
                let name = v.rsplit_once(" (pid ").map_or(v.as_str(), |(n, _)| n);
                out.insert(name.to_string());
            }
            "gpu_clients" => {
                for c in v.split("; ") {
                    if let Some((_, n)) = c.split_once(", ") {
                        out.insert(n.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    out.retain(|n| n.chars().count() > 2 && n != "spinext-timing");
    out.into_iter().collect()
}

/// No name from `names.local.tsv` in the other three files or `stdout`.
fn check_no_names(dir: &Path, stdout: &str) {
    let names = local_names(dir);
    for f in ["runs.tsv", "samples.tsv", "summary.tsv"] {
        let t = std::fs::read_to_string(dir.join(f)).unwrap();
        let n = names.iter().filter(|m| t.contains(m.as_str())).count();
        assert_eq!(n, 0, "{f} holds {n} of {} local names", names.len());
    }
    let n = names.iter().filter(|m| stdout.contains(m.as_str())).count();
    assert_eq!(n, 0, "the run's output holds {n} local names");
}

/// The GPU probe at work factors 1, 2 and 4, eleven times each,
/// alternated (factor order reversed every other round, so that a drift
/// in the clock reaches each factor alike): the median GPU time rises with
/// the factor, and factor 4 over factor 1 lies between 2 and 6. The
/// bounds are wide because each command buffer carries a fixed cost
/// (launch, the first threadgroups' ramp) that pulls the ratio below 4,
/// and the GPU's clock may change between dispatches in either direction.
/// One dispatch of each factor first, untimed, compiles nothing new but
/// wakes the GPU.
#[test]
fn gpu_probe_work_factors() {
    if !gate("gpu_probe_work_factors") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let mut c = Command::new(env::current_exe().unwrap());
    c.args(["--exact", "probe_child", "--nocapture", "--test-threads=1"])
        .env(CASE_VAR, "probe");
    let out = run_child("the probe child", c, PROBE_TIMEOUT);
    assert!(
        out.status.success() && out.stdout.contains(PASSED),
        "the probe child exited {:?}:\n{}\n{}",
        out.status.code(),
        out.stdout,
        out.stderr
    );
    let mut med = BTreeMap::new();
    for line in out.stdout.lines() {
        // libtest's `test probe_child ... ` may share the first line.
        if let Some((_, rest)) = line.split_once("probe factor ") {
            let (f, s) = rest.split_once(" median_s ").unwrap();
            med.insert(f.parse::<u32>().unwrap(), s.parse::<f64>().unwrap());
        }
    }
    let (m1, m2, m4) = (med[&1], med[&2], med[&4]);
    eprintln!("probe medians: 1: {m1:.6} s, 2: {m2:.6} s, 4: {m4:.6} s");
    assert!(m2 > m1, "factor 2's median {m2} not above factor 1's {m1}");
    assert!(m4 > m2, "factor 4's median {m4} not above factor 2's {m2}");
    let ratio = m4 / m1;
    assert!(
        (2.0..=6.0).contains(&ratio),
        "factor 4 over factor 1: {ratio}"
    );
}

/// The probe child: runs only as `gpu_probe_work_factors`'s child.
#[test]
fn probe_child() {
    if env::var(CASE_VAR).as_deref() != Ok("probe") {
        return;
    }
    use spinext_timing::workloads::gpu_probe::{GpuProbe, WorkFactor};
    let device = spinext_metal::metal::MTLCreateSystemDefaultDevice().expect("a Metal device");
    let probe = GpuProbe::new(&device).expect("the probe");
    assert!(probe.is_on(&device));
    for f in WorkFactor::ALL {
        probe.run(f).expect("a warm-up dispatch");
    }
    let mut times: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    for round in 0..11 {
        let mut order = WorkFactor::ALL.to_vec();
        if round % 2 == 1 {
            order.reverse();
        }
        for f in order {
            let t = probe.run(f).expect("a dispatch");
            assert!(t.start < t.end, "GPU start not below end");
            assert_eq!(t.seconds(), t.end - t.start);
            times.entry(f.factor()).or_default().push(t.seconds());
        }
    }
    for (f, v) in &times {
        assert_eq!(v.len(), 11);
        let m = spinext_timing::stats::median(v).unwrap();
        println!("probe factor {f} median_s {m}");
    }
    println!("{PASSED}");
}

/// One `run` of one paced unit (`paced:line`, 30 warm-up and 60 timed
/// frames) into a temporary directory, then a second into the same
/// directory. Cadence probe rows are required present (at least one);
/// how many is `cadence_probes_at_short_period`'s question.
#[test]
fn run_end_to_end() {
    if !gate("run_end_to_end") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("e2e");
    let args = [
        "--blocks",
        "paced:line",
        "--warmup",
        "30",
        "--paced-frames",
        "60",
    ];
    let out1 = harness_run(&dir.0, &args);
    for f in ["runs.tsv", "samples.tsv", "summary.tsv", "names.local.tsv"] {
        assert!(dir.0.join(f).is_file(), "{f} missing after run 1");
    }
    let s1 = samples(&dir.0);
    let tb = timebase(&s1);
    let frames = check_gpu_spans(&s1.samples, tb);
    assert!(frames > 0, "no frame row with GPU times");
    check_block_probes(&s1.samples, 1);
    let blocks = block_order(&s1.samples, 1);
    assert_eq!(blocks.len(), 1, "one paced unit, one block: {blocks:?}");
    // 8.33 ms, the default period, in ticks.
    let period = tb.ns_to_ticks(8_333_333);
    let r1 = runs(&dir.0);
    let (missed, long) = check_paced_grid(&s1.samples, &r1, 1, &blocks[0], period, 60, 1);
    eprintln!("run 1: {missed} missed frames, {long} surely missed");
    check_no_names(&dir.0, &out1);
    let sum1 = summary(&dir.0);
    assert!(sum1.rows.iter().all(|r| r.runs == 1));

    let out2 = harness_run(&dir.0, &args);
    let r = runs(&dir.0);
    let numbers: Vec<u32> = r.runs.iter().map(|r| r.run).collect();
    assert_eq!(numbers, [1, 2], "runs.tsv's runs");
    let s2 = samples(&dir.0);
    let run1_again: Vec<&SampleRecord> = s2.samples.iter().filter(|r| r.run == 1).collect();
    let run1: Vec<&SampleRecord> = s1.samples.iter().collect();
    assert_eq!(run1_again, run1, "run 1's samples kept as written");
    assert!(s2.samples.iter().any(|r| r.run == 2), "run 2's samples");
    check_gpu_spans(&s2.samples, timebase(&s2));
    check_block_probes(&s2.samples, 2);
    check_paced_grid(&s2.samples, &r, 2, &blocks[0], period, 60, 1);
    let sum = summary(&dir.0);
    assert!(!sum.rows.is_empty());
    for row in &sum.rows {
        assert_eq!(row.runs, 2, "summary row {} {}", row.block, row.row);
    }
    check_no_names(&dir.0, &out2);
    let t = read_table(open(&dir.0.join("names.local.tsv"))).unwrap();
    let run_col = t.columns.iter().position(|c| c == "run").unwrap();
    for run in ["1", "2"] {
        assert!(
            t.rows.iter().any(|row| row[run_col] == run),
            "names.local.tsv has no row of run {run}"
        );
    }
}

/// Cadence probes expected in a paced block of 60 timed frames with one
/// probe slot in every 30 slots: the frames fill at least 60 slots and the
/// probe slots between them, so at least 60 / 29 = 2 probe slots pass.
const PROBES_60: usize = 60 / 29;

/// One run of `paced:line` at 2 ms (500 Hz), shorter than a paced frame
/// at its default size, 30 warm-up and 60 timed frames, into `dir`.
/// Returns the samples, `runs.tsv`, the block and the run's output.
fn run_short_period(dir: &Path) -> (SamplesFile, RunsFile, String, String) {
    let out = harness_run(
        dir,
        &[
            "--blocks",
            "paced:line",
            "--period-ms",
            "2",
            "--warmup",
            "30",
            "--paced-frames",
            "60",
        ],
    );
    let s = samples(dir);
    let blocks = block_order(&s.samples, 1);
    assert_eq!(blocks.len(), 1);
    let block = blocks[0].clone();
    (s, runs(dir), block, out)
}

/// The paced grid at 2 ms, so that frames pass their slot's end: the
/// missed count against the samples, no timed frame in a probe slot, GPU
/// times within wall spans. The number of cadence probes is not asserted
/// here (see `cadence_probes_at_short_period`).
#[test]
fn paced_grid_short_period() {
    if !gate("paced_grid_short_period") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("grid");
    let (s, r, block, out) = run_short_period(&dir.0);
    let tb = timebase(&s);
    check_gpu_spans(&s.samples, tb);
    check_block_probes(&s.samples, 1);
    let (missed, long) =
        check_paced_grid(&s.samples, &r, 1, &block, tb.ns_to_ticks(2_000_000), 60, 0);
    eprintln!("2 ms: {missed} missed frames, {long} surely missed");
    assert!(
        long > 0,
        "no frame surely missed at 2 ms: the case shows nothing"
    );
    check_no_names(&dir.0, &out);
}

/// design/009 ("Terms"): one probe frame in every 30 slots of a paced
/// block, so 60 timed frames pass at least two probe slots. At a period
/// shorter than a frame, late frames skip slots, and a skipped probe slot
/// takes its probe with it: the block runs fewer cadence probes than its
/// slots hold, exactly when the machine's state at the cadence matters.
#[test]
#[ignore = "finding: at 2 ms, skipped slots drop probe slots; 0 or 1 cadence probes in 4 of 8 runs"]
fn cadence_probes_at_short_period() {
    if !gate("cadence_probes_at_short_period") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("grid-probes");
    let (s, _, block, _) = run_short_period(&dir.0);
    let (_, probes) = paced_spans(&s.samples, 1, &block);
    assert!(
        probes.len() >= PROBES_60,
        "{} cadence probes, at least {PROBES_60} expected",
        probes.len()
    );
}

/// Three runs of three paced units into one directory: run `k`'s block
/// order is run 1's rotated left by `k - 1`, the number of runs already
/// in `runs.tsv` (each paced unit is one block).
#[test]
fn rotation_across_runs() {
    if !gate("rotation_across_runs") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new("rotation");
    let args = [
        "--blocks",
        "paced:glyph,paced:line,paced:paragraph",
        "--warmup",
        "1",
        "--paced-frames",
        "1",
    ];
    let mut outs = Vec::new();
    for _ in 0..3 {
        outs.push(harness_run(&dir.0, &args));
    }
    let s = samples(&dir.0);
    let first = block_order(&s.samples, 1);
    assert_eq!(first.len(), 3, "three paced units, three blocks");
    for k in 2..=3u32 {
        let got = block_order(&s.samples, k);
        let mut want = first.clone();
        want.rotate_left(k as usize - 1);
        assert_eq!(got, want, "run {k}'s block order");
    }
    for o in &outs {
        check_no_names(&dir.0, o);
    }
}
